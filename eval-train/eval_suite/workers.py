"""Isolated execution. The controller owns the model meter, workspace diff and verdict."""

from __future__ import annotations

import base64
from contextlib import suppress
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
import threading
import time
import urllib.error
import urllib.request
import uuid

from .token_proxy import TokenAllocationProxy


ARM_OPTIONS = {
    "profile": "--turn-profile",
    "inquiry_prompt": "--inquiry-prompt",
    "analyst_prompt": "--analyst-prompt",
}


def digest(path: Path) -> str:
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def files(root: Path) -> dict:
    """Only ordinary files can cross into a fresh grader or build."""
    if root.is_symlink() or not root.is_dir():
        raise ValueError("invalid working tree root")
    out = {}
    for p in sorted(root.rglob("*")):
        if p.is_symlink() or not (p.is_dir() or p.is_file()):
            raise ValueError("unsupported entry: " + str(p.relative_to(root)))
        if p.is_file():
            out[p.relative_to(root).as_posix()] = (digest(p), bool(p.stat().st_mode & 0o111))
    return out


def changed(before: dict, after: dict) -> list[str]:
    return sorted(k for k in before.keys() | after.keys() if before.get(k) != after.get(k))


def _docker(name, work, *, grading=False):
    (work / "logs").mkdir(exist_ok=True)
    return [
        "docker",
        "run",
        "--rm",
        "--name",
        name,
        "--pull",
        "never",
        "--network",
        "none",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--pids-limit",
        # The bank-account reference launches 1,000 threads alongside CMake and the test runner.
        "1024" if grading else "512",
        "--user",
        f"{os.getuid()}:{os.getgid()}",
        "--env",
        "HOME=/tmp",
        "-v",
        f"{work}/project:/work/project",
        "-v",
        f"{work}/logs:/work/logs",
        "-w",
        "/work/project",
    ]


def _stop(proc, name):
    if name:
        subprocess.run(["docker", "kill", name], capture_output=True, timeout=30)
    if proc.poll() is None:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass


class _Watchdog(threading.Thread):
    """Calls `expire` once `timeout` seconds have passed on the worker's clock: real time plus the
    replaying meter's current offset."""

    def __init__(self, timeout, expire, offset):
        super().__init__(daemon=True)
        self.timeout, self.expire, self.offset = timeout, expire, offset
        self.stopped = threading.Event()
        self.began = time.monotonic()

    def run(self):
        while not self.stopped.wait(0.25):
            if time.monotonic() - self.began + self.offset() >= self.timeout:
                self.expire()
                return

    def cancel(self):
        self.stopped.set()


def _exchange(proc, proxy, prompts, timeout, checkpoint):
    """The container has no network. Forward only the fixed endpoint over stdio."""
    proc.stdin.write(json.dumps(prompts).encode() + b"\n")
    proc.stdin.flush()
    for line in proc.stdout:
        path, encoded = json.loads(line)
        if path == "checkpoint":
            checkpoint(encoded)
            proc.stdin.write(b"continue\n")
            proc.stdin.flush()
            continue
        if path != "/v1/chat/completions":
            raise ValueError("unexpected model endpoint")
        if hasattr(proxy, "relay_chat"):
            content_type, body = proxy.relay_chat(json.loads(base64.b64decode(encoded, validate=True)))
            payload = [200, content_type, base64.b64encode(body).decode()]
        else:
            req = urllib.request.Request(
                proxy.root_url + path,
                data=base64.b64decode(encoded),
                headers={"Content-Type": "application/json"},
            )
            try:
                response = urllib.request.urlopen(req, timeout=timeout)
            except urllib.error.HTTPError as err:
                response = err
            with response:
                payload = [
                    response.code,
                    response.headers.get_content_type(),
                    base64.b64encode(response.read()).decode(),
                ]
        proc.stdin.write(json.dumps(payload).encode() + b"\n")
        proc.stdin.flush()


def local_deadlines(config, timeout, now):
    """A common wall deadline for every follow-up. Default behavior is unchanged."""
    shell = config.get("shell_timeout", 60)
    tail = config.get("last_shell_reserve")
    finish = min(timeout // 2, shell + 35)
    limits = {}
    if "correction_files" in config:
        names = config["correction_files"]
        if (tail is not None or not config.get("image") or config.get("model") != "coder"
                or config.get("objective") != "local_accuracy" or "shell_timeout" not in config
                or finish != shell + 35 or shell < 2 or not isinstance(names, list) or not names
                or any(not isinstance(name, str) or Path(name).name != name
                       or Path(name).suffix not in (".hpp", ".cpp") for name in names)
                or len(set(names)) != len(names)):
            raise ValueError("invalid isolated correction configuration")
        contract = dict(editable=names, recheck_seconds=2)
        if config.get("public_support"):
            contract["support"] = config["public_support"]
        limits["CODEBOX_EVAL_CORRECTION_FILES"] = json.dumps(contract)
        limits["CODEBOX_EVAL_SHELL_FINISH_BY"] = str(now + timeout - 35)
    if tail is not None:
        if (type(tail) is not int or not 0 < tail <= shell
                or "shell_timeout" not in config or tail + 35 > finish):
            raise ValueError("invalid last shell reserve")
        finish = tail + 35
        limits["CODEBOX_EVAL_SHELL_FINISH_BY"] = str(now + timeout - 35)
    limits["CODEBOX_EVAL_FINISH_BY"] = str(now + timeout - finish)
    return limits


def solve(config, arm, work, prompts, evidence, *, controller_meter=None):
    """Return the external execution status, consumed tokens and actual request count."""
    logs = work / "logs"
    logs.mkdir()
    binary = Path(arm["binary"])
    if digest(binary) != arm["sha256"]:
        raise ValueError("binary changed since planning")
    timeout = config["timeout"]
    model = config["model"]
    image = config.get("image")
    name = "evaluation-" + uuid.uuid4().hex if image else None
    opts = []
    for key, flag in ARM_OPTIONS.items():
        if arm.get(key):
            if digest(Path(arm[key])) != arm[key + "_sha256"]:
                raise ValueError(f"{key} changed since planning")
            opts.extend([flag, f"/worker/{key}" if image else arm[key]])
    if "correction_files" in config and (len(prompts) != 1 or controller_meter is None
            or not config.get("context_window")):
        raise ValueError("correction requires one metered worker turn")
    snapshots = []

    def checkpoint(index):
        if index != len(snapshots) or index >= len(prompts) - 1:
            raise ValueError("unexpected checkpoint")
        tree = work / "project"
        dest = work / f"checkpoint-{index}"
        if image:
            subprocess.run(["docker", "pause", name], check=True, capture_output=True, timeout=15)
        try:
            files(tree)
            shutil.copytree(tree, dest)
            snapshots.append(dest)
        finally:
            if image:
                subprocess.run(
                    ["docker", "unpause", name], check=True, capture_output=True, timeout=15
                )

    if controller_meter is not None and not image:
        raise ValueError("controller relay requires an isolated image")
    with controller_meter or TokenAllocationProxy(
        config["endpoint"],
        expected_model=model,
        token_limit=config["token_cap"],
        reasoning_effort=config.get("reasoning_effort"),
        max_output_tokens=config.get("max_output_tokens"),
        context_window=config.get("context_window"),
        reply_reserve=config.get("reply_reserve"),
        timeout_secs=timeout,
        log_path=evidence / "usage.jsonl",
    ) as meter:
        env = {
            "PATH": os.environ["PATH"],
            "HOME": str(work),
            "CODEBOX_BASE_URL": meter.base_url,
            "CODEBOX_API_KEY": "local",
            "NO_PROXY": "127.0.0.1,localhost",
        }
        limits = {}
        if config.get("context_window"):
            limits["CODEBOX_CONTEXT_WINDOW"] = str(config["context_window"])
            if config.get("objective") == "local_accuracy":
                limits["CODEBOX_REPLY_RESERVE"] = str(config["reply_reserve"])
                # Reserve time for the last shell action and a short final response.
                # Use one cutoff for every turn in this worker, including follow-ups.
                limits.update(local_deadlines(config, timeout, int(time.time())))
                effort = config["reasoning_effort"]
                if effort == "none":
                    effort = "off"
                limits["CODEBOX_REASONING_EFFORT"] = effort
            else:
                limits["CODEBOX_MAX_OUTPUT_TOKENS"] = str(config["max_output_tokens"])
                limits["CODEBOX_EPISODE_TOKENS"] = str(config["token_cap"])
        if "shell_timeout" in config:
            limits["CODEBOX_EVAL_SHELL_SECONDS"] = str(config["shell_timeout"])
        if getattr(meter, "clock_offset", None) is not None and "CODEBOX_EVAL_FINISH_BY" in limits:
            # A replaying meter keeps the worker's deadlines on the stored run's time.
            limits["CODEBOX_EVAL_CLOCK_FILE"] = "/work/logs/clock" if image else str(logs / "clock")
            meter.start_clock(int(limits["CODEBOX_EVAL_FINISH_BY"]))
        env.update(limits)
        if image:
            cmd = _docker(name, work) + [
                "-i",
                "-v",
                f"{binary}:/worker/rig:ro",
                "-v",
                f"{Path(__file__).with_name('relay.py').resolve()}:/worker/relay.py:ro",
                "--env",
                "CODEBOX_API_KEY=local",
            ]
            for key, value in limits.items():
                cmd.extend(["--env", f"{key}={value}"])
            for key in ARM_OPTIONS:
                if arm.get(key):
                    cmd.extend(["-v", f"{arm[key]}:/worker/{key}:ro"])
            cmd += ["--entrypoint", "python3", image, "-I", "/worker/relay.py", model, *opts]
        else:
            # Explicitly limited to development on a trusted binary and disposable host.
            cmd = [
                str(binary),
                "--mode",
                "write",
                "--provider",
                "openai",
                "--model",
                model,
                "--trace-out",
                str(logs / "trace.jsonl"),
                "--no-session-log",
                *opts,
            ]
            cmd += ["--json", "-p", prompts[0]] if len(prompts) == 1 else ["--session-jsonl"]
        with (
            (evidence / "stderr.log").open("wb") as err,
            subprocess.Popen(
                cmd,
                cwd=work / "project",
                env=None if image else env,
                start_new_session=True,
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=err,
            ) as proc,
        ):
            expired = threading.Event()

            def expire():
                expired.set()
                _stop(proc, name)

            transport_failed = False
            if getattr(meter, "clock_offset", None) is not None:
                timer = _Watchdog(timeout, expire, meter.clock_offset)
            else:
                timer = threading.Timer(timeout, expire)
            timer.start()
            try:
                if image:
                    _exchange(proc, meter, prompts, timeout, checkpoint)
                    proc.wait()
                elif len(prompts) > 1:
                    with (logs / "output.jsonl").open("wb") as output:
                        for index, prompt in enumerate(prompts):
                            proc.stdin.write(json.dumps(prompt).encode() + b"\n")
                            proc.stdin.flush()
                            reply = proc.stdout.readline()
                            if not reply:
                                break
                            json.loads(reply)
                            output.write(reply)
                            if index + 1 < len(prompts):
                                checkpoint(index)
                    proc.stdin.close()
                    proc.wait()
                else:
                    output, _ = proc.communicate()
                    (logs / "output.jsonl").write_bytes(output)
            except (BrokenPipeError, TimeoutError):
                transport_failed = True
                _stop(proc, name)
            finally:
                timer.cancel()
                timer.join()
                if proc.poll() is None:
                    _stop(proc, name)
                # A killed relay can leave buffered input. Close it here so Popen's
                # second flush cannot replace a timeout with a broken pipe exception.
                if proc.stdin is not None:
                    with suppress(BrokenPipeError):
                        proc.stdin.close()
    records = meter.snapshot_records()
    for file in ("trace.jsonl", "output.jsonl"):
        p = logs / file
        if p.is_file() and not p.is_symlink() and not logs.is_symlink():
            shutil.copyfile(p, evidence / file)
    trace_usage = None
    if (evidence / "trace.jsonl").exists():
        try:
            entries = [
                json.loads(line) for line in (evidence / "trace.jsonl").read_text().splitlines()
            ]
            usage = [e["usage"] for e in entries if e.get("usage")]
            if usage:
                trace_usage = sum(u["prompt_tokens"] + u["completion_tokens"] for u in usage)
        except (ValueError, KeyError, TypeError, AttributeError):
            pass
    tokens = sum(r.provider_prompt_tokens + r.provider_completion_tokens for r in records)
    observed = tokens
    status = "timeout" if expired.is_set() else ("ok" if proc.returncode == 0 else "invalid")
    # A cancelled stream can consume tokens without returning its final usage chunk.
    # Preserve completed calls as a lower bound and withhold the episode total.
    if (
        expired.is_set()
        or transport_failed
        or not records
        or any(not r.usage_observed or r.status_code != 200 for r in records)
    ):
        tokens = None
        if not expired.is_set():
            status = "invalid"
    if status == "ok" and len(snapshots) != len(prompts) - 1:
        status = "violation"
    if meter.blocked in {"invalid stream", "usage mismatch", "token count unavailable"}:
        status = "invalid"
    elif meter.blocked == "unexpected request":
        status = "violation"
    elif meter.blocked == "limit" or (tokens is not None and config["token_cap"] is not None and tokens > config["token_cap"]):
        status = "limit"
    return {
        "status": status,
        "tokens": tokens,
        "observed_tokens": observed,
        "trace_tokens": trace_usage,
        "calls": len(records),
    }


def _bound_panel_tests(project, seconds):
    """Bound only executable runs in the grader's disposable panel copy.

    Reserve exit 124 for timeout itself. A test that exits 124 on its own
    is an ordinary failure. Leave compiler and Docker failures separate.
    """
    if type(seconds) is not int or seconds <= 0:
        raise ValueError("invalid test deadline")
    original = '"$tmp/test" > "$tmp/output"'
    for script, code in (("check.sh", 81), ("grade.sh", 82)):
        path = project / script
        text = path.read_text()
        if text.splitlines().count(original) != 1:
            raise ValueError("unexpected panel test launcher")
        bounded = (
            f"""timeout --verbose --kill-after=2s {seconds}s sh -c '"$1" || exit 1' _ "$tmp/test" > "$tmp/output" || {{
    rc=$?
    case "$rc" in
        124) exit {code} ;;
        125|126|127|137) exit 125 ;;
        *) exit 1 ;;
    esac
}}"""
        )
        path.write_text(text.replace(original, bounded))


def grade(config, task, tree, evidence):
    """Run evaluator-owned checks in a new workspace without the solver or its build outputs."""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        project = root / "project"
        shutil.copytree(tree, project)
        shutil.copytree(Path(task["folder"]) / "hidden", project, dirs_exist_ok=True)
        seconds = config.get("panel_test_seconds")
        if seconds is not None:
            if not config.get("image") or task["test_command"] != "sh check.sh && sh grade.sh":
                raise ValueError("isolated panel checks required")
            _bound_panel_tests(project, seconds)
        name = None
        cmd = ["sh", "-ec", task["test_command"]]
        if config.get("image"):
            name = "verify-" + uuid.uuid4().hex
            cmd = _docker(name, root, grading=True) + ["--entrypoint", "sh", config["image"], *cmd[1:]]
        with (
            evidence.open("wb") as log,
            subprocess.Popen(
                cmd,
                cwd=project,
                stdout=log,
                stderr=subprocess.STDOUT,
                start_new_session=True,
                env=None if name else {"HOME": tmp, "PATH": os.environ["PATH"]},
            ) as proc,
        ):
            try:
                rc = proc.wait(timeout=task.get("test_timeout_sec", 120))
            except subprocess.TimeoutExpired:
                _stop(proc, name)
                return "invalid"
        if seconds is not None and rc in (81, 82):
            return "example_timeout" if rc == 81 else "hidden_timeout"
        if rc in (125, 126, 127) or (seconds is not None and rc == 137):
            return "invalid"
        return "pass" if rc == 0 else "fail"


def qualify(config, task, evidence):
    folder = Path(task["folder"])
    with tempfile.TemporaryDirectory() as tmp:
        tree = Path(tmp) / "control"
        shutil.copytree(folder / "workspace", tree)
        if grade(config, task, tree, evidence / "base.log") != "fail":
            raise ValueError(f"{task['id']}: unchanged tree did not fail the check")
        shutil.copytree(folder / "solution", tree, dirs_exist_ok=True)
        if grade(config, task, tree, evidence / "reference.log") != "pass":
            raise ValueError(f"{task['id']}: reference solution did not pass")
        for i, command in enumerate(task.get("checkpoints", [])):
            if (
                grade(
                    config, dict(task, test_command=command), tree, evidence / f"reference-{i}.log"
                )
                != "pass"
            ):
                raise ValueError("reference failed intermediate check")


def trial(config, task, arm, evidence):
    start = time.monotonic()
    folder = Path(task["folder"])
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        work = root / "solver"
        tree = work / "project"
        shutil.copytree(folder / "workspace", tree)
        before = files(tree)
        result = solve(config, arm, work, task["prompts"], evidence)
        if result["status"] == "ok":
            commands = [*task.get("checkpoints", []), task["test_command"]]
            result["checks"] = []
            for i, command in enumerate(commands):
                last = i == len(commands) - 1
                snapshot = tree if last else work / f"checkpoint-{i}"
                output = evidence if last else evidence / f"turn-{i + 1}"
                output.mkdir(exist_ok=True)
                status, edits = verify(
                    config, dict(task, test_command=command), snapshot, before, output
                )
                result["checks"].append(status)
                result["edits"] = edits
                result["status"] = status
                if status != "pass":
                    break
    result["passed"] = result["status"] == "pass"
    result["seconds"] = round(time.monotonic() - start, 3)
    return result


def verify(config, task, tree, before, evidence):
    folder = Path(task["folder"])
    try:
        edits = changed(before, files(tree))
    except ValueError:
        return "violation", []
    locked = set(task.get("forbidden_modified_paths", [])) | files(folder / "hidden").keys()
    clean = evidence / "submission"
    shutil.copytree(folder / "workspace", clean)
    for name in edits:
        if name.startswith(".git/") or any(
            name == path or name.startswith(path.rstrip("/") + "/") or path.startswith(name + "/")
            for path in locked
        ):
            return "violation", edits
        if name.startswith(("build/", ".cache/")) and name not in before:
            continue
        p = clean / name
        if p.is_dir() or any(parent.is_file() for parent in p.parents):
            return "violation", edits
        if (tree / name).is_file():
            p.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(tree / name, p)
        elif p.is_file():
            p.unlink()
    if not changed(before, files(clean)):
        (evidence / "verifier.log").write_text("No submitted changes.\n")
        return "missing_edit", edits
    return grade(config, task, clean, evidence / "verifier.log"), edits
