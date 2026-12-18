"""Run PC CodeBox and a plain CLI control through the same authenticated Mac CLI."""

import argparse
from queue import Queue
import fcntl
import json
from pathlib import Path
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import uuid

from eval_suite import campaign, workers
from . import cli_host, controller, protocol, provider, report
from .__main__ import publish, verified_controls

LINK_POLICY = Path(__file__).with_name("link.toml")
LINK_SHA256 = "e49335202a600dbefd3ee6806fb367563fdb6facef27555f19dbb7277435d9c2"
SHIM = Path(__file__).with_name("cli_shim.py").resolve()
MODEL = provider.MODEL
send_lock = threading.Lock()


def send(msg):
    with send_lock:
        print(json.dumps(msg), flush=True)


class DispatchRefused(ValueError):
    """The controller declined a call before handing it to the provider."""


class Broker:
    def __init__(self):
        self.info = json.loads(sys.stdin.readline())
        if self.info["host_sha256"] != cli_host.host_digest():
            raise ValueError("host script differs")
        self.pending = {}
        threading.Thread(target=self.listen, daemon=True).start()

    def listen(self):
        try:
            for line in os.fdopen(os.dup(0), "rb"):
                msg = json.loads(line)
                f = self.pending.get(msg["key"])
                if f:
                    f.put(msg)
        finally:
            for f in list(self.pending.values()):
                f.put(None)

    def call(self, req, timeout, check):
        key = uuid.uuid4().hex
        f = self.pending[key] = Queue()
        end = time.monotonic() + timeout + 1
        try:
            send(dict(req, key=key, timeout=max(1, timeout - 1)))
            while True:
                msg = f.get(timeout=max(0.1, end - time.monotonic()))
                if not msg:
                    raise EOFError("lost CLI host")
                if "check" in msg:
                    if req["mode"] != "plain":
                        raise ValueError("unexpected feedback")
                    send(dict(key=key, public=check(msg["check"])))
                else:
                    return msg["data"]
        finally:
            self.pending.pop(key, None)


def usage(result):
    events = result["events"]
    sessions = [e["thread_id"] for e in events if e["type"] == "thread.started"]
    counts = [e["usage"] for e in events if e["type"] == "turn.completed"]
    if len(sessions) != 1 or len(counts) != 1 or any(e["type"] == "turn.failed" for e in events):
        raise ValueError("missing CLI usage")
    u = counts[0]
    if any(
        type(u[k]) is not int or u[k] < 0
        for k in ("input_tokens", "output_tokens", "cached_input_tokens")
    ):
        raise ValueError("invalid CLI counts")
    if u["cached_input_tokens"] > u["input_tokens"] or not u["input_tokens"]:
        raise ValueError("inconsistent CLI counts")
    return dict(
        response_id=sessions[0],
        status_code=200,
        usage_observed=True,
        model=MODEL,
        reasoning_effort="low",
        provider_prompt_tokens=u["input_tokens"],
        provider_completion_tokens=u["output_tokens"],
        cached_input=u["cached_input_tokens"],
    )


def codebox(plan, work, question, call, deadline, evidence):
    logs = work / "logs"
    logs.mkdir()
    binary = Path(plan["binary"]["binary"])
    if workers.digest(binary) != plan["binary"]["sha256"]:
        raise ValueError("binary drift")
    name = "luna-" + uuid.uuid4().hex
    mounts = []
    options = []
    if plan.get("cli", {}).get("repair_profile") == "recheck":
        if workers.digest(LINK_POLICY) != LINK_SHA256:
            raise ValueError("changed header linkage policy")
        mounts = ["-v", f"{LINK_POLICY}:/worker/link.toml:ro"]
        options = ["--turn-profile", "/worker/link.toml"]
    cmd = workers._docker(name, work) + [
        "-v",
        f"{binary}:/worker/rig:ro",
        "-v",
        f"{SHIM}:/worker/cli:ro",
        *mounts,
        "--env",
        "CODEBOX_CODEX_BIN=/worker/cli",
        "--entrypoint",
        "/worker/rig",
        plan["image"],
        "--provider",
        "codex-cli",
        "--model",
        MODEL,
        *(["--deduplicate-reads"] if plan.get("transport") == "rrsi-cli" and not plan.get("legacy") else []),
        "--mode",
        "write",
        *options,
        "--trace-out",
        "/work/logs/trace.jsonl",
        "--no-session-log",
        "--json",
        "-p",
        question,
    ]
    output = evidence / "output.jsonl"
    with (
        output.open("wb") as out,
        (evidence / "stderr.log").open("wb") as err,
        subprocess.Popen(
            cmd, stdin=subprocess.DEVNULL, stdout=out, stderr=err, start_new_session=True
        ) as proc,
    ):
        try:
            while proc.poll() is None:
                if time.monotonic() >= deadline:
                    raise TimeoutError
                for path in logs.glob("*.request"):
                    if path.is_symlink() or path.stat().st_size > 3_000_000:
                        raise ValueError("invalid worker message")
                    data = campaign.read(path)
                    if set(data) - {"prompt", "schema"}:
                        raise ValueError("unexpected worker payload")
                    path.unlink()
                    reply = call(data)
                    tmp = path.with_suffix(".tmp")
                    with tmp.open("x") as stream:
                        stream.write(reply["answer"])
                    tmp.replace(path.with_suffix(".reply"))
                time.sleep(0.05)
        finally:
            if proc.poll() is None:
                workers._stop(proc, name)
            trace = logs / "trace.jsonl"
            if trace.is_file() and not trace.is_symlink():
                shutil.copyfile(trace, evidence / "trace.jsonl")
        if proc.returncode or not (evidence / "trace.jsonl").is_file():
            raise ValueError("worker failed")
    handoff = controller.completion(output)
    if handoff == "unparseable":
        raise ValueError("bad completion")
    return handoff


def trial(plan, task, arm, evidence, timeout, broker, *, checkpoint=None):
    start = time.monotonic()
    deadline = start + timeout
    spent = calls = 0
    pending = False
    reason = handoff = None
    status = "invalid"
    edits = []
    folder = Path(task["folder"])
    try:
        if campaign.fingerprint(workers.files(folder)) != task["sha256"]:
            raise ValueError("task changed")
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            tree = work / "project"
            shutil.copytree(folder / "workspace", tree)
            before = workers.files(tree)
            question = (
                "Fix the C++ implementation in "
                + ", ".join(task["editable"])
                + ". "
                + task["prompt"]
                + "\nSave the changes on disk. Only change the listed files. "
                "Stay inside this task. Run sh check.sh and report the result."
            )

            def check(files):
                if set(files) != set(before) - {"check.sh"}:
                    raise ValueError("invalid public file set")
                with tempfile.TemporaryDirectory() as scratch:
                    base = Path(scratch)
                    (base / "hidden").mkdir()
                    candidate = base / "public"
                    shutil.copytree(folder / "workspace", candidate)
                    for n, content in files.items():
                        if n not in task["editable"] and (candidate / n).read_text() != content:
                            raise ValueError("attempted change to locked public file")
                        (candidate / n).write_text(content)
                    log = base / "result.log"
                    result = workers.grade(
                        plan,
                        dict(folder=str(base), test_command="sh check.sh", test_timeout_sec=40),
                        candidate,
                        log,
                    )
                    if result == "invalid":
                        raise ValueError("invalid public check")
                    return {"pass": result == "pass", "log": log.read_text(errors="replace")[:5000]}

            class BudgetReached(Exception):
                pass

            # Plain CLI and the explicit paired incumbent are historical controls.
            adaptive = arm not in ("B", "old") and plan.get("delivery") == "state-aware"
            cap = plan.get("token_cap") or 200000
            original = {n: (tree / n).read_text() for n in task["editable"]} if adaptive else {}
            review_enabled = plan.get("public_review", False)
            if review_enabled:
                from . import public_review

                if (review_enabled is not True or not adaptive or checkpoint is not None
                        or plan.get("scope") != public_review.SCOPE or task.get("split") != "evolve"
                        or plan.get("transport") == "rrsi-cli"):
                    raise ValueError("public review requires isolated development")
                initial_public = {n: (tree / n).read_text() for n in before}
            contract = plan.get("contract_review")
            if contract is not None:
                from . import contract_review

                if not review_enabled:
                    raise ValueError("unapproved contract review")
                contract_review.validate(contract)
            reviewed = False
            corrected = False

            def call(data):
                nonlocal corrected
                if checkpoint is not None:
                    if not adaptive or plan.get("scope") != "offline checkpoint replay":
                        raise ValueError("checkpoint outside isolated replay")
                    if spent < cap and checkpoint.stop(calls, spent, cap):
                        return checkpoint.finish(tree, data)
                result = issue(data)
                if (
                    adaptive
                    and calls == 1
                    and spent < cap
                    and time.monotonic() < deadline
                    and "repair_state" in result
                    and not result.get("malformed_action")
                    and result.get("empty_operations")
                    and not corrected
                ):
                    if checkpoint is not None and checkpoint.stop(calls, spent, cap):
                        return checkpoint.finish(tree, data)
                    corrected = True
                    result = issue(data, correction=True)
                return result

            def issue(data, correction=False):
                nonlocal spent, calls, pending, reviewed
                if spent >= cap:
                    raise BudgetReached()
                left = deadline - time.monotonic()
                if left <= 0:
                    raise TimeoutError
                source = {
                    n: (tree / n).read_text()
                    for n in before
                    if (tree / n).is_file()
                    and not (tree / n).is_symlink()
                    and (tree / n).stat().st_size < 1_000_000
                }
                req = dict(data, files=source, mode="plain" if arm == "B" else "codebox")
                if adaptive:
                    from paired.delivery import request_state

                    req["repair_state"] = request_state(
                        source, task["editable"], original, calls, correction
                    )
                if review_enabled and not reviewed and left >= 20:
                    inputs = (req, initial_public, original, plan["image"], min(15, left - 5))
                    if contract is None:
                        req, coverage = public_review.review(*inputs)
                    else:
                        req, coverage = contract_review.review(*inputs, contract)
                    if coverage is not None:
                        campaign.lock(evidence / "public-review.json", dict(step=calls, **coverage))
                        reviewed = True
                        left = deadline - time.monotonic()
                        if left <= 0:
                            raise TimeoutError
                pending = True
                if adaptive or plan.get("transport") == "rrsi-cli":
                    campaign.write(evidence / f"request-{calls}.json", req)
                try:
                    result = broker.call(req, left, check)
                except DispatchRefused:
                    campaign.lock(evidence / "refused.json", dict(
                        call=calls, request_digest=campaign.fingerprint(req),
                        observed_tokens=spent, status="not_dispatched",
                    ))
                    pending = False
                    raise
                if adaptive:
                    result["requested_state"] = req["repair_state"]
                campaign.write(evidence / f"cli-{calls}.json", result)
                if result.get("error") == "timeout":
                    raise TimeoutError
                if result.get("error"):
                    raise ValueError("CLI error")
                record = usage(result)
                record.update(request_digest=campaign.fingerprint(req), seconds=result["seconds"])
                with (evidence / "usage.jsonl").open("a") as ledger:
                    print(json.dumps(record), file=ledger)
                spent += record["provider_prompt_tokens"] + record["provider_completion_tokens"]
                calls += 1
                pending = False
                if adaptive and result.get("repair_state") != req["repair_state"]:
                    raise ValueError("repair state mismatch")
                return result

            if arm == "B":
                reply = call(dict(prompt=question))
                handoff = "answered" if reply["answer"].strip() else "unanswered"
                if reply.get("violation") or set(reply["files"]) != set(before):
                    status = "violation"
                else:
                    for name, content in reply["files"].items():
                        (tree / name).write_text(content)
            else:
                try:
                    handoff = codebox(plan, work, question, call, deadline, evidence)
                    if checkpoint is not None and checkpoint.active:
                        checkpoint.verify(tree, handoff)
                        handoff = "checkpoint_" + handoff
                except BudgetReached:
                    handoff = "budget_exhausted"
            if not calls or time.monotonic() > deadline:
                raise TimeoutError
            if status != "violation":
                status, edits = controller.grade(plan, task, tree, before, evidence)
    except Exception as exc:
        status = "timeout" if isinstance(exc, TimeoutError) else "invalid"
        reason = str(exc)[:180] or type(exc).__name__
    row = dict(
        status=status,
        passed=status == "pass",
        edits=edits,
        handoff=handoff,
        reason=reason,
        revision=MODEL,
        calls=calls,
        observed_tokens=spent,
        tokens=None if pending or not calls else spent,
        over_reference=spent > 200000,
        seconds=round(time.monotonic() - start, 3),
    )
    if plan.get("transport")=="rrsi-cli":
        return row
    send(
        dict(
            progress=[
                task.get("id", "delivery"),
                arm,
                status,
                handoff,
                calls,
                spent,
                row["seconds"],
                reason,
            ]
        )
    )
    return row


def cli_plan(plan, info):
    return dict(plan, cli=info, revision=MODEL, transport="codex-cli",
                token_cap=None, delivery="state-aware")


def live(args, plan):
    broker = Broker()
    out = args.out
    run_plan = cli_plan(plan, broker.info)
    campaign.lock(out / "cli-plan.json", run_plan)

    def execute(*a):
        return trial(*a, broker=broker)

    if args.action == "probe":
        controller.delivery(run_plan, out / "cli-probe", execute=execute)
        campaign.write(
            out / "cli-probe.json",
            dict(
                plan=campaign.fingerprint(run_plan),
                evidence=campaign.fingerprint(workers.files(out / "cli-probe")),
            ),
        )
        send(dict(progress="live delivery complete"))
        return
    if campaign.read(out / "cli-probe.json") != dict(
        plan=campaign.fingerprint(run_plan),
        evidence=campaign.fingerprint(workers.files(out / "cli-probe")),
    ):
        raise ValueError("mismatched probe")
    controller.run_study(run_plan, out, execute=execute)
    protocol.check_frozen(plan)
    rows = report.ledger(run_plan, out)
    summary = report.summarize(run_plan, rows, campaign.read(out / "execution.json")["reasons"])
    campaign.write(out / "ledger.json", rows)
    campaign.write(out / "baseline.json", dict(summary, plan=campaign.fingerprint(run_plan)))
    send(dict(progress={k: summary[k] for k in ("complete", "groups", "stops")}))


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("action", choices=("probe", "run", "audit"))
    ap.add_argument("out", type=Path)
    args = ap.parse_args()
    out = args.out.resolve()
    with (out / "controller.lock").open("a") as guard:
        fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
        plan = campaign.read(out / "plan.json")
        protocol.check_frozen(plan)
        verified_controls(out, plan)
        if args.action == "audit":
            cli = campaign.read(out / "cli-plan.json")
            if (
                cli_plan(plan, cli["cli"])
                != cli
            ):
                raise ValueError("plan mismatch")
            publish(cli, out)
        else:
            live(args, plan)


if __name__ == "__main__":
    main()
