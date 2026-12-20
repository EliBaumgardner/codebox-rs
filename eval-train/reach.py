#!/usr/bin/env python3
"""Judge a harness build only where it changes what the model is sent. See guide/reach.md.

bank      Label each stored reply by the situation it left. No container and no model.
replay    Feed stored replies through a build until its request differs. Containers, no model.
screen    Join a replay with the bank: reach, failures inside it, tokens a live check needs.
continue  From each differing request run the build live and grade it. Uses the model.
decide    Apply the whole promotion rule to a finished sweep: gain, each area, protected families, price.
inherit   Write the accepted build's record: the parent's stored runs with the changed ones replaced.
difference  Show what the candidate's harness did differently at the point each run diverged. No model.

--free-close answers a request that only asks for the closing report (the files are saved, the public
check passed, nothing was flagged) with a fixed sentence instead of the model.

Two routes, chosen by the inventory's plan: "cli" (Luna through its CLI host, the default) and "kernel" (the
harness calls an OpenAI-compatible endpoint such as the local coder; see reach_kernel.py and callrecord.py).

Run from a frozen evaluator copy of the code that produced the inventory, so the request digest is
computed the same way: PYTHONPATH=<that copy> python3 -B reach.py ...
"""

import argparse
import callrecord
from concurrent.futures import ThreadPoolExecutor
import difflib
import json
from math import comb
import os
import random
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
import uuid

from eval_suite import campaign, workers
from luna import controller
import luna.cli_study as study

EDITS = {"write_file", "edit_file"}
USABLE = ("pass", "fail", "missing_edit")
CAP = 200000
SECONDS = 240
CLOSING = "The requested changes are saved on disk and sh check.sh passed."
FREE = dict(provider_prompt_tokens=0, provider_completion_tokens=0, cached_input=0, seconds=0, free=True)


def closing_only(prompt):
    """True when the harness is only waiting for the closing report: the last thing in the conversation
    is a batch of tool results with no failure and no finding, its last public check passed after the
    last edit of the batch, and some edit was saved."""
    body = prompt.rsplit("\n## The message to answer", 1)[0]
    turns = re.split(r"(?m)^### Turn \d+ \[", body)
    if len(turns) < 2 or not turns[-1].startswith("TOOL_RESULTS]"):
        return False
    last = turns[-1]
    if "[VIOLATION]" in last or "[POST_EDIT_CHECK]" in last or "[STOP_GATE]" in last:
        return False
    results = re.findall(r"\[TOOL_RESULT [^\]]*name=(\w+) status=(\w+)\](.*?)\[/TOOL_RESULT\]", last, flags=re.S)
    if not results or any(status != "OK" for _, status, _ in results):
        return False
    checks = [i for i, (name, _, _) in enumerate(results) if name == "shell"]
    if not checks or "[exit code 0]" not in results[checks[-1]][2]:
        return False
    if any(name in ("edit", "write") for name, _, _ in results[checks[-1] + 1:]):
        return False
    return bool(re.search(r"\[TOOL_RESULT [^\]]*name=(edit|write) status=OK\]", body))


def sign_p(wins, losses):
    """One-sided exact chance of at least this many wins among the changed runs when nothing changed."""
    n = wins + losses
    return sum(comb(n, k) for k in range(wins, n + 1)) / 2 ** n if n else 1.0


def baseline_pass(args, b, row):
    """The outcome a continued run is compared with. `stored` (the default): the bank's recorded outcome,
    valid when a continuation starts from the very state the stored run was in. `parent`: the unchanged
    parent continued live from the same state (--pair-parent 1). Use it for a bank rebuilt from traces
    (reach_derive.py), whose continuations lack what the stored run carried forward, such as the model's
    reasoning, so the stored outcome is no longer the parent's outcome from that state. None when the row
    has no settled parent continuation."""
    if getattr(args, "baseline", "stored") != "parent":
        return bool(b["passed"])
    if row["at"] is None:
        if (row.get("parent") or not row.get("meter_complete") or row.get("same_files") is not True or row.get("calls") != 0
                or row.get("tokens") != 0 or row.get("matched") != len(b["tokens"])
                or row.get("status") != b["status"] or row.get("handoff") != b.get("handoff")
                or row.get("replayed_tokens", 0) + row.get("freed_tokens", 0) != sum(b["tokens"])):
            raise ValueError("unexplained effect outside trigger: " + row["key"])
        return bool(b["passed"])
    twin = row.get("parent") or {}
    if (twin.get("error") or twin.get("status") not in USABLE or twin.get("at") != row["at"]
            or twin.get("why") != "forced" or row.get("why") != "request differs"
            or twin.get("replayed_tokens") != row["replayed_tokens"]
            or row["replayed_tokens"] != sum(b["tokens"][:row["at"]])
            or twin.get("key") != row["key"]
            or any(x.get("matched") != row["at"] or not x.get("meter_complete")
                   or type(x.get("tokens")) is not int or x["tokens"] <= 0
                   or x.get("status") not in USABLE for x in (row, twin))):
        return None
    return twin["status"] == "pass"


def note(*words):
    print(*words, file=sys.stderr, flush=True)


def kernel(plan):
    return plan.get("route") == "kernel"


def stored(inventory):
    """Complete CodeBox attempts with one stored reply and digest per call."""
    plan = campaign.read(inventory / "plan.json")
    if kernel(plan):
        import reach_kernel
        return reach_kernel.stored(inventory)
    tasks = {t["id"]: t for t in plan["tasks"]}
    rows = []
    for entry in campaign.read(inventory / "ledger.json"):
        if entry["arm"] not in ("A", "A2") or entry["status"] not in USABLE:
            continue
        folder = inventory / "trials" / entry["key"]
        ledger = folder / "usage.jsonl"
        use = [json.loads(x) for x in ledger.read_text().splitlines() if x.strip()] if ledger.is_file() else []
        if not use or len(use) != entry["calls"]:
            continue
        if any(not (folder / f"cli-{k}.json").is_file() for k in range(len(use))):
            continue
        rows.append((entry, folder, use))
    return plan, tasks, rows


def label(step):
    """The situation one reply left, read only from what the harness itself observed."""
    calls = step.get("tool_calls") or []
    seen = {o.get("call_id"): str(o.get("content")) for o in step.get("observations") or []}
    if not calls:
        return "no_tool_call"
    if not any(c["name"] in EDITS for c in calls):
        return "tools_no_edit"
    checks = [seen.get(c["id"], "") for c in calls if c["name"] == "run_shell"]
    if not checks:
        return "edit_unchecked"
    if "exit code 0" not in checks[-1]:
        return "edit_public_fail"
    if any("POST_EDIT_CHECK" in text for text in seen.values()):
        return "edit_public_pass_finding"
    return "edit_public_pass_clean"


def checked(text):
    """A shell result that shows check.sh passing. `echo "exit=$?"` after a failing check still ends in
    exit code 0, so a non-zero exit= printed by the command counts as a failure."""
    return "[exit code 0]" in text and not re.search(r"\bexit=[1-9]", text)


def state(steps, k):
    """The situation after reply k on the kernel route, read from the whole conversation so far: the
    local model edits in one reply and runs the check in a later one, so one reply alone says too little."""
    if not steps[k].get("tool_calls"):
        return "no_tool_call"
    edit = None
    for i in range(k + 1):
        for j, c in enumerate(steps[i].get("tool_calls") or []):
            if c["name"] in EDITS:
                edit = (i, j)
    if edit is None:
        return "tools_no_edit"
    check, findings = None, False
    for i in range(edit[0], k + 1):
        seen = {o.get("call_id"): str(o.get("content")) for o in steps[i].get("observations") or []}
        for j, c in enumerate(steps[i].get("tool_calls") or []):
            if (i, j) < edit:
                continue
            text = seen.get(c["id"], "")
            # The post-edit check reports on the edit's own result.
            findings = findings or "POST_EDIT_CHECK" in text
            if (i, j) == edit:
                continue
            if c["name"] == "run_shell" and "check.sh" in json.dumps(c.get("arguments")):
                check = text
    if check is None:
        return "edit_unchecked"
    if not checked(check):
        return "edit_public_fail"
    return "edit_public_pass_finding" if findings else "edit_public_pass_clean"


def bank(inventory, out):
    plan, tasks, rows = stored(inventory)
    adaptive = plan.get("delivery") == "state-aware" and not kernel(plan)
    situation = state if kernel(plan) or adaptive else (lambda steps, k: label(steps[k]))
    runs = []
    for entry, folder, use in rows:
        trace = folder / "trace.jsonl"
        steps = []
        if trace.is_file():
            steps = [s for s in map(json.loads, trace.read_text().splitlines()) if s.get("source") == "agent"]
        if adaptive:
            # The first empty work order is clarified inside the host, before the kernel sees it.
            if len(use) > 1 and campaign.read(folder / "cli-1.json").get("repair_state", {}).get("correction"):
                steps.insert(0, {})
            if len(steps) != len(use):
                raise ValueError(f"unaligned call trace for {entry['key']}")
        runs.append(dict(
            key=entry["key"], task=entry["task"], area=tasks[entry["task"]].get("area"),
            family=tasks[entry["task"]].get("family", entry["task"]),
            status=entry["status"], passed=entry["passed"], handoff=entry.get("handoff"),
            observer=entry.get("observer"), attempt_id=entry.get("attempt_id"), aligned=len(steps) == len(use),
            tokens=[u["provider_prompt_tokens"] + u["provider_completion_tokens"] for u in use],
            cached=[u["cached_input"] for u in use],
            output=[u["provider_completion_tokens"] for u in use],
            seconds=[u["seconds"] for u in use],
            after=[situation(steps, k) if k < len(steps) else "no_tool_call" for k in range(len(use))],
        ))
    first = {}
    for r in runs:
        s = first.setdefault(r["after"][0], dict(runs=0, passed=0, families=set(), first_tokens=0, later_tokens=0))
        s["runs"] += 1
        s["passed"] += r["passed"]
        s["families"].add(r["task"])
        s["first_tokens"] += r["tokens"][0]
        s["later_tokens"] += sum(r["tokens"][1:])
    for s in first.values():
        s["families"] = len(s["families"])
    data = dict(inventory=str(inventory), runs=runs, after_first_reply=first,
                total_tokens=sum(sum(r["tokens"]) for r in runs),
                aligned=sum(r["aligned"] for r in runs))
    campaign.write(out, data)
    note(f"{len(runs)} runs, {data['total_tokens']} tokens, trace steps match calls in {data['aligned']}")
    for name, s in sorted(first.items()):
        note(f"  {name}: runs {s['runs']}, passed {s['passed']}, families {s['families']}, "
             f"tokens after the first reply {s['later_tokens']}")


class Differs(Exception):
    pass


class Budget(Exception):
    pass


def launch(plan, build, work, question, evidence, call, deadline):
    """The stored worker launch with the build's binary, flags and read-only mounts."""
    name = "reach-" + uuid.uuid4().hex
    cmd = workers._docker(name, work) + ["-v", f"{build['binary']}:/worker/rig:ro", "-v", f"{study.SHIM}:/worker/cli:ro"]
    for host, inside in build["mounts"]:
        cmd += ["-v", f"{host}:{inside}:ro"]
    cmd += [
        "--env", "CODEBOX_CODEX_BIN=/worker/cli", "--entrypoint", "/worker/rig", plan["image"],
        "--provider", "codex-cli", "--model", study.MODEL, *build["args"],
        "--mode", "write", "--trace-out", "/work/logs/trace.jsonl", "--no-session-log", "--json", "-p", question,
    ]
    logs = work / "logs"
    with (
        (evidence / "output.jsonl").open("wb") as out,
        (evidence / "stderr.log").open("wb") as err,
        subprocess.Popen(cmd, stdin=subprocess.DEVNULL, stdout=out, stderr=err, start_new_session=True) as proc,
    ):
        try:
            while proc.poll() is None:
                if time.monotonic() >= deadline[0]:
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
        if proc.returncode:
            raise ValueError("worker failed")
    return controller.completion(evidence / "output.jsonl")


def one(plan, task, entry, folder, use, build, out, live=None, force_at=None, purse=None, repeat=0):
    """Replay one stored attempt. With `live`, continue past the first differing request on the model."""
    key = entry["key"]
    evidence = out / "trials" / (key if not repeat else f"{key}.r{repeat + 1}")
    evidence.mkdir(parents=True)
    replies = [campaign.read(folder / f"cli-{k}.json") for k in range(len(use))]
    adaptive = plan.get("delivery") == "state-aware"
    digests = [u["request_digest"] for u in use]
    row = dict(key=key, task=entry["task"], stored_status=entry["status"], stored_calls=len(use),
               matched=0, at=None, why=None, status=None, tokens=0, calls=0, handoff=None, error=None,
               free=[], freed_tokens=0, replayed_tokens=0, same_files=None, repeat=repeat)
    deadline = [time.monotonic() + SECONDS]
    spent = [0]
    elapsed = [0.0]
    keep = live is not None or build.get("record")

    def record(k, reply, line):
        if keep:
            campaign.write(evidence / f"cli-{k}.json", reply)
            with (evidence / "usage.jsonl").open("a") as ledger:
                print(json.dumps(line), file=ledger)

    try:
        home = Path(task["folder"])
        if campaign.fingerprint(workers.files(home)) != task["sha256"]:
            raise ValueError("task changed")
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            tree = work / "project"
            shutil.copytree(home / "workspace", tree)
            before = workers.files(tree)
            question = (
                "Fix the C++ implementation in " + ", ".join(task["editable"]) + ". " + task["prompt"]
                + "\nSave the changes on disk. Only change the listed files. "
                "Stay inside this task. Run sh check.sh and report the result."
            )

            def refuse(_):
                raise ValueError("unexpected feedback")

            original = {n: (tree / n).read_text() for n in task["editable"]} if adaptive else {}

            def call(data):
                first = row["matched"] + row["calls"] == 0
                result = issue(data)
                if (adaptive and first and result.get("empty_operations") and not result.get("malformed_action")
                        and spent[0] < CAP and time.monotonic() < deadline[0]):
                    result = issue(data, correction=True)
                return result

            def issue(data, correction=False):
                source = {
                    n: (tree / n).read_text() for n in before
                    if (tree / n).is_file() and not (tree / n).is_symlink() and (tree / n).stat().st_size < 1_000_000
                }
                req = dict(data, files=source, mode="codebox")
                k = row["matched"] + row["calls"]
                if adaptive:
                    from paired.delivery import request_state
                    req["repair_state"] = request_state(source, task["editable"], original, k, correction)
                    tools = study.cli_host.catalog(data["prompt"])
                    if not {"read", "edit", "shell"} <= tools.keys():
                        raise ValueError("missing repair tools")
                digest = campaign.fingerprint(req)
                free = bool(build.get("free_close")) and closing_only(data["prompt"])
                if adaptive:
                    free = (free and not correction and bool(req["repair_state"]["changed"])
                            and "situation-rule" not in data["prompt"]
                            and "check.sh" in data["prompt"].rsplit("### Turn ", 2)[-2])
                if row["at"] is None:
                    same = k < len(digests) and digest == digests[k]
                    if same and k != force_at:
                        if build.get("keep_requests"):
                            campaign.write(evidence / f"request-{k}.json", req)
                        row["matched"] += 1
                        stored_tokens = use[k]["provider_prompt_tokens"] + use[k]["provider_completion_tokens"]
                        if free:
                            row["free"].append(k)
                            row["freed_tokens"] += stored_tokens
                            record(k, dict(answer=CLOSING, free=True), dict(FREE, request_digest=digest))
                            return {"answer": CLOSING}
                        # The stored attempt had used this much of its allowance when it reached this state.
                        spent[0] += stored_tokens
                        elapsed[0] += use[k]["seconds"]
                        row["replayed_tokens"] += stored_tokens
                        record(k, replies[k], use[k])
                        return replies[k]
                    row["at"] = k
                    row["why"] = "forced" if same else "extra request" if k >= len(digests) else "request differs"
                    if build.get("keep_requests"):
                        campaign.write(evidence / f"request-{k}.json", req)
                    deadline[0] = time.monotonic() + max(30, SECONDS - elapsed[0])
                if free:
                    row["free"].append(k)
                    row["calls"] += 1
                    record(k, dict(answer=CLOSING, free=True), dict(FREE, request_digest=digest))
                    return {"answer": CLOSING}
                if live is None:
                    raise Differs
                if adaptive and k >= plan["call_limit"]:
                    raise ValueError("repair call limit reached")
                if spent[0] >= CAP:
                    raise Budget
                if purse is not None and not purse.take():
                    raise Budget
                left = deadline[0] - time.monotonic()
                if left <= 0:
                    raise TimeoutError
                result = live.call(req, left, refuse)
                if adaptive:
                    result["requested_state"] = req["repair_state"]
                campaign.write(evidence / f"cli-{k}.json", result)
                if result.get("error"):
                    raise TimeoutError if result["error"] == "timeout" else ValueError("CLI error")
                line = study.usage(result)
                line.update(request_digest=digest, seconds=result["seconds"])
                with (evidence / "usage.jsonl").open("a") as ledger:
                    print(json.dumps(line), file=ledger)
                used = line["provider_prompt_tokens"] + line["provider_completion_tokens"]
                spent[0] += used
                row["tokens"] += used
                row["calls"] += 1
                if purse is not None:
                    purse.charge(used)
                if adaptive:
                    import hashlib
                    profile = study.cli_host.active_profile(req, plan["cli"]["repair_profile"])
                    prompt, _ = study.cli_host.worker_prompt(req, profile=profile)
                    if (result.get("repair_state") != req["repair_state"] or result.get("malformed_action")
                            or result.get("repair_profile", "control") != profile
                            or result.get("catalog") != list(tools)
                            or result.get("protocol_sha256") != hashlib.sha256(prompt.encode()).hexdigest()):
                        raise ValueError("unverified work order or repair route")
                return result

            try:
                row["handoff"] = launch(plan, build, work, question, evidence, call, deadline)
            except Differs:
                row["unresolved"] = True
                return row
            except Budget:
                row["handoff"] = "budget_exhausted"
            if row["at"] is None and row["matched"] != len(digests):
                row["at"], row["why"] = row["matched"], "fewer requests"
            kept = folder / "submission"
            row["same_files"] = all(
                (tree / n).is_file()
                and (tree / n).read_text() == ((kept / n) if (kept / n).is_file() else (home / "workspace" / n)).read_text()
                for n in task["editable"]
            )
            if adaptive:
                from luna import completion
                if row["handoff"] == "budget_exhausted":
                    raise ValueError("incomplete repair at token limit")
                actual = campaign.read(evidence / "output.jsonl")["policy"]["profile"]["active_guardrails"]
                if actual != tomllib.loads(study.LINK_POLICY.read_text())["active_guardrails"]:
                    raise ValueError("recheck guardrails differ")
                if row["at"] is None and row["same_files"] and row["handoff"] == entry["handoff"]:
                    row["status"] = entry["status"]
                    if keep and kept.is_dir():
                        shutil.copytree(kept, evidence / "submission")
                else:
                    status, edits = controller.grade(plan, task, tree, before, evidence)
                    row.update(status=status, edits=edits, passed=status == "pass")
                    checks = completion.assess(task["id"], row, evidence, plan["image"])
                    row.update(completion.scored(row, checks))
            elif row["same_files"] and not row["tokens"] and row["handoff"] != "budget_exhausted":
                # Same saved files as the stored attempt and no model call: the stored grade stands.
                row["status"] = entry["status"]
                if keep and kept.is_dir():
                    shutil.copytree(kept, evidence / "submission")
            else:
                row["status"], row["edits"] = controller.grade(plan, task, tree, before, evidence)
    except Exception as exc:
        row["error"] = ("timeout" if isinstance(exc, TimeoutError) else str(exc)[:180]) or type(exc).__name__
    if keep:
        callrecord.observe(plan, evidence, row)
    return row


class Purse:
    """A hard ceiling on live tokens. A call in flight can finish above it; no new call starts."""

    def __init__(self, limit):
        self.limit, self.used, self.lock = limit, 0, threading.Lock()

    def take(self):
        with self.lock:
            return self.used < self.limit

    def charge(self, n):
        with self.lock:
            self.used += n


def build_of(args, plan=None):
    if plan is not None and kernel(plan):
        spec = dict(binary=args.binary)
        if getattr(args, "profile", None):
            spec["profile"] = args.profile
        return campaign._arm(Path.cwd(), spec)
    binary = Path(args.binary).resolve()
    mounts = []
    for item in args.mount or []:
        host, inside = item.split(":", 1)
        mounts.append((str(Path(host).resolve()), inside))
    return dict(binary=str(binary), sha256=workers.digest(binary), args=list(args.rig_arg or []),
                mounts=mounts, mount_sha256=[workers.digest(Path(h)) for h, _ in mounts])


def sweep(args, live=None):
    inventory = args.inventory.resolve()
    out = args.out.resolve()
    out.mkdir(parents=True)
    plan, tasks, rows = stored(inventory)
    parent = (plan.get("reach") or {}).get("build")
    if kernel(plan):
        parent = parent or plan["binary"]
        if not args.binary:
            args.binary, args.profile = parent["binary"], parent.get("profile")
    elif not args.binary and not args.rig_arg and not args.mount and parent:
        # An inherited record replays through the build that produced it unless a candidate is named.
        args.binary = parent["binary"]
        args.rig_arg = parent["args"]
        args.mount = [f"{h}:{i}" for h, i in parent["mounts"]]
    if not args.binary:
        args.binary = plan["binary"]["binary"]
    build = build_of(args, plan)
    if plan.get("delivery") == "state-aware" and not kernel(plan):
        from rrsi import transport
        if (plan["runner"] != workers.digest(Path(__file__)) or plan["transport_digest"] != transport.version()
                or plan["cli"]["repair_profile"] != "recheck"):
            raise ValueError("changed replay controller")
        if live is not None and live.info != plan["cli"]:
            raise ValueError("changed Luna host")
        if build["sha256"] != plan["binary"]["sha256"] or workers.digest(study.LINK_POLICY) != study.LINK_SHA256:
            raise ValueError("changed rule parent or header policy")
        if not build["args"] and not build["mounts"]:
            build.update(args=["--turn-profile", "/worker/link.toml"],
                         mounts=[(str(study.LINK_POLICY), "/worker/link.toml")], mount_sha256=[study.LINK_SHA256])
        if live is not None and getattr(args, "sequential", None):
            screened = campaign.read(args.sequential)
            if screened["inventory"] != str(inventory) or any(
                    json.loads(json.dumps(value)) != screened["build"][key] for key, value in build.items()
            ) or bool(args.free_close) != screened["build"]["free_close"]:
                raise ValueError("continuation differs from the replayed build")
    build["keep_requests"] = bool(getattr(args, "keep_requests", False))
    build["free_close"] = bool(args.free_close)
    build["record"] = bool(args.record)
    wanted = set(args.keys.split(",")) if args.keys else None
    rows = [r for r in rows if wanted is None or r[0]["key"] in wanted][: args.limit or None]
    # A run the parent passed can be continued more than once: any failure among them is evidence of harm.
    again = getattr(args, "pass_repeats", 1) if live is not None else 1
    rows = [r + (i,) for r in rows for i in range(again if r[0]["passed"] else 1)]
    purse = Purse(args.max_tokens) if live is not None else None
    done = []
    model = model_of(plan, args)
    pair = getattr(args, "pair_parent", None)
    runs = cal = None
    if pair or getattr(args, "sequential", None):
        if not args.bank:
            sys.exit("--pair-parent and --sequential need --bank")
        runs = {r["key"]: r for r in campaign.read(args.bank)["runs"]}
    if pair == "auto":
        import reach_noise
        if not args.calibration:
            sys.exit("--pair-parent auto needs --calibration")
        cal = reach_noise.Calibration(args.calibration)
    if pair:
        parent_args = argparse.Namespace(**vars(args))
        if kernel(plan):
            parent_args.binary, parent_args.profile = parent["binary"], parent.get("profile")
        else:
            spec = parent or plan["binary"]
            parent_args.binary = spec["binary"]
            parent_args.rig_arg = spec.get("args") or []
            parent_args.mount = [f"{h}:{i}" for h, i in spec.get("mounts") or []]
        parent_build = dict(build_of(parent_args, plan), keep_requests=build["keep_requests"],
                            free_close=build["free_close"], record=build["record"])
    paired = getattr(args, "baseline", "stored") == "parent"
    if paired:
        if not pair or not args.bank or not args.parent_replay:
            raise ValueError("paired mode needs both replays and a bank")
        if (not args.sequential or args.force_at is not None or args.seed is None or not args.record
                or args.resume or args.early_accept or args.allowances != "fixed" or args.test != "fixed"):
            raise ValueError("paired mode requires a frozen replay, --record, --seed and fixed final look")
        screen_data = campaign.read(args.sequential)
        if (screen_data["inventory"] != str(inventory) or
                any(screen_data["build"].get(k) != json.loads(json.dumps(v)) for k, v in build.items()
                    if k not in ("record", "keep_requests"))):
            raise ValueError("paired replay identity drift")
        parent_data = campaign.read(args.parent_replay)
        if (parent_data["inventory"] != str(inventory)
                or any(parent_data["build"].get(k) != json.loads(json.dumps(v))
                       for k, v in parent_build.items() if k not in ("record", "keep_requests"))
                or len(parent_data["rows"]) != len(runs)
                or {r["key"] for r in parent_data["rows"]} != set(runs)):
            raise ValueError("parent replay identity drift")
        for row in parent_data["rows"]:
            b = runs[row["key"]]
            if (row["error"] or row["at"] is not None or not row["same_files"] or row["status"] != b["status"]
                    or row["matched"] != len(b["tokens"]) or row["handoff"] != b["handoff"]):
                raise ValueError("parent replay drift")
        if any(key not in runs for key in (r["key"] for r in screen_data["rows"])):
            raise ValueError("unknown screen key")
        for r in screen_data["rows"]:
            if r["at"] is None:
                b = runs[r["key"]]
                if not r["same_files"] or r["handoff"] != b["handoff"] or r["status"] != b["status"]:
                    raise ValueError("nontrigger outcome changed")
        assignment = arm_order(screen_data["rows"], args.seed)
        from rrsi.objectives import digest, seal, save
        protocol = seal(dict(assignment=assignment, bank=digest(args.bank), parent=digest(args.parent_replay),
                             screen=digest(args.sequential), plan=digest(plan), seed=args.seed, jobs=args.jobs,
                             ceiling=args.max_tokens, controller=digest(Path(__file__)),
                             options={k: getattr(args, k) for k in DECISION_OPTIONS}))
        save(out / "comparison.json", protocol)
    chooser = random.Random(f"{getattr(args, 'seed', None)}:pair")
    choose_lock = threading.Lock()

    def run_one(entry, folder, use, repeat, which, where, force):
        if kernel(plan):
            import reach_kernel
            return reach_kernel.one(plan, tasks[entry["task"]], entry, folder, use, which, where, live, force, purse,
                                    repeat, seed=getattr(args, "seed", None))
        return one(plan, tasks[entry["task"]], entry, folder, use, which, where, live, force, purse, repeat)

    def work(item):
        entry, folder, use, repeat = item
        force = None
        if args.force_at is not None and args.force_at < len(use):
            force = args.force_at
        if live is not None and args.force_at is not None and force is None:
            return None
        if paired:
            at, first = assignment[entry["key"]]
            twin = None
            if at is not None and first:
                twin = run_one(entry, folder, use, repeat, parent_build, out / "parent", at)
                if twin["error"] or not twin.get("meter_complete") or twin["at"] != at:
                    return dict(twin, parent=twin, error="invalid parent before child", tokens=0)
            row = run_one(entry, folder, use, repeat, build, out, force)
            if row["at"] != at:
                row["error"] = "trigger drift"
            if at is not None:
                if not first and not row["error"]:
                    twin = run_one(entry, folder, use, repeat, parent_build, out / "parent", at)
                if twin:
                    row["parent"] = dict(twin, chance=1., situation=situation_of(runs[entry["key"]], at))
                row["parent_first"] = first
            return row
        row = run_one(entry, folder, use, repeat, build, out, force)
        if pair and row["at"] is not None and row["status"] is not None and not row["error"]:
            where = situation_of(runs[entry["key"]], row["at"]) if entry["key"] in runs else None
            q = cal.pair_chance(model, where, list(runs.values()), runs[entry["key"]]["passed"]) if cal else float(pair)
            with choose_lock:
                draw = chooser.random()
            if where is not None and draw < q:
                # The parent continued live from the same state: its grade against the stored one is a
                # measurement of noise exactly where this candidate acts.
                twin = run_one(entry, folder, use, repeat, parent_build, out / "parent", row["at"])
                row["parent"] = {k: twin.get(k) for k in ("at", "why", "status", "tokens", "calls", "error")}
                row["parent"].update(situation=where, chance=round(q, 3))
        done.append(row)
        msg = f"{len(done)}/{len(rows)} {row['key']} " + (
            "identical" if row["at"] is None and not row["error"] and not row["free"]
            else f"at call {row['at']} {row['why']} free {row['free']} {row['status'] or row['error'] or 'needs the model'}"
            + (f" parent {row['parent']['status']}" if row.get("parent") else ""))
        study.send(dict(progress=msg)) if live is not None and not kernel(plan) else note(msg)
        return row

    stop = None
    resumed_tokens = 0
    if getattr(args, "resume", None):
        if not getattr(args, "sequential", None) or live is None:
            sys.exit("--resume needs --sequential")
        earlier = campaign.read(args.resume)
        if json.loads(json.dumps(build)) != earlier["build"]:
            sys.exit("--resume: the earlier sweep ran another build")
        resumed_tokens = earlier["live_tokens"]
    if getattr(args, "sequential", None) and live is not None:
        result, stop = sequential(args, rows, runs, work, model)
    else:
        with ThreadPoolExecutor(args.jobs) as pool:
            result = [r for r in pool.map(work, rows) if r]
    campaign.write(out / ("continue.json" if live is not None else "replay.json"),
                   dict(inventory=str(inventory), build=build, force_at=args.force_at, rows=result, model=model,
                        baseline=getattr(args, "baseline", "stored"),
                        protocol=protocol["sha256"] if paired else None,
                        pairing=assignment if paired else None, ceiling=getattr(args, "max_tokens", None),
                        live_tokens=(purse.used if purse else 0) + resumed_tokens, stop=stop,
                        resumed=str(args.resume.resolve()) if getattr(args, "resume", None) else None,
                        paired=sum(bool(r.get("parent")) for r in result)))
    same = sum(r["at"] is None and not r["error"] for r in result)
    msg = (f"{len(result)} runs: {same} identical, {sum(r['at'] is not None for r in result)} differ, "
           f"{sum(bool(r['error']) for r in result)} errors, {sum(bool(r.get('unresolved')) for r in result)} need the model, "
           f"{sum(len(r['free']) for r in result)} closing reports answered without the model")
    study.send(dict(progress=msg)) if live is not None and not kernel(plan) else note(msg)


def arm_order(rows, seed):
    if len({r["key"] for r in rows}) != len(rows) or any(r.get("error") for r in rows):
        raise ValueError("invalid screen")
    keys = sorted(r["key"] for r in rows if r["at"] is not None)
    rng = random.Random(f"{seed}:arm-order")
    rng.shuffle(keys)
    first = set(keys[rng.randrange(2)::2])
    return {r["key"]: (r["at"], r["key"] in first) for r in rows}


def sequential(args, rows, runs, work, model):
    """Continue the reached runs most able to decide first and stop as soon as the decision is known.

    A hold is declared only when no outcome of the runs left can change it (exact curtailment), which cannot
    raise the rate of wrong acceptances. With --early-accept an advance is declared only once every reached
    stored pass has settled: the runs left are stored failures, which can only add wins, so that is exact too.

    With --sample-passes the reached stored passes outside the protected families are not all continued.
    Stage 1 continues every stored failure and every protected pass. The number n of other passes to run is
    then chosen from stage 1's wins, as the fewest for which the candidate would still advance if none of
    them broke, and n passes are drawn at random without replacement. At the n-th settled pass the losses
    among all of them are bounded from above (exact hypergeometric, at half the error allowance), and the
    candidate advances if it still gains enough, and passes the gain test at the other half, with every
    unrun pass the bound allows counted as lost. Otherwise the remaining passes are continued in the same
    random order and the ordinary decision is made on all of them, which carries no sampling error. Holds
    stay exact throughout."""
    import reach_noise
    replay = {r["key"]: r for r in campaign.read(args.sequential)["rows"] if not r.get("repeat")}
    stable = {}
    for b in runs.values():
        stable[b["task"]] = stable.get(b["task"], True) and b["passed"]
    reached = [r for r in rows if replay.get(r[0]["key"], {}).get("at") is not None]
    settled_free = [r for r in rows if replay.get(r[0]["key"], {}).get("at") is None]
    # Planned reach, before any live run: what the allowances are computed over.
    planned = [(situation_of(runs[r[0]["key"]], replay[r[0]["key"]]["at"]), bool(runs[r[0]["key"]]["passed"]),
                str(runs[r[0]["key"]].get("area")), bool(stable[runs[r[0]["key"]]["task"]])) for r in reached]
    r = rule(args, runs, planned, args.calibration, model)
    rng = random.Random(f"{args.seed}:order")
    by_key = {}
    for item in reached:
        by_key.setdefault(item[0]["key"], []).append(item)
    keys = [row["key"] for row in reach_noise.order([dict(key=k) for k in by_key], runs, stable, rng)]
    sampling = getattr(args, "sample_passes", False)
    pool = []
    if sampling:
        if getattr(args, "pass_repeats", 1) != 1:
            sys.exit("--sample-passes bounds one continuation per stored pass; leave --pass-repeats at 1")
        pool = [k for k in keys if runs[k]["passed"] and (getattr(args, "sample_protected", False) or not stable[runs[k]["task"]])]
        # A random permutation of the pool, drawn apart from the order of stage 1; the sample is its head.
        random.Random(f"{args.seed}:sample").shuffle(pool)
        inside = set(pool)
        keys = [k for k in keys if k not in inside] + pool
    queue = [item for k in keys for item in by_key[k]]
    paired = getattr(args, "baseline", "stored") == "parent"
    if paired and (sampling or getattr(args, "pass_repeats", 1) != 1 or str(getattr(args, "pair_parent", "")) not in ("1", "1.0")):
        sys.exit("--baseline parent compares every run with its parent continuation: it needs --pair-parent 1, "
                 "--pass-repeats 1 and no --sample-passes")
    if paired and (set(replay) != set(runs) or set(by_key) != {k for k in replay if replay[k]["at"] is not None}
                   or len({b.get("family", b["task"]) for b in runs.values()}) != len(runs) or args.early_accept):
        raise ValueError("paired mode needs one complete assignment per family")
    prior = {}
    if getattr(args, "resume", None):
        # An earlier sweep of this candidate, stopped too soon: its rows are settled again here in the same
        # order, as if just run, and the sweep goes on from where it stopped.
        if sampling or getattr(args, "pass_repeats", 1) != 1:
            sys.exit("--resume needs --pass-repeats 1 and no --sample-passes")
        prior = {x["key"]: x for x in campaign.read(args.resume)["rows"] if not x.get("repeat")}
        free_keys = {item[0]["key"] for item in settled_free}
        head = {item[0]["key"] for item in queue[:len(prior) - len(free_keys & set(prior))]}
        if set(prior) != head | (free_keys & set(prior)):
            sys.exit("--resume: the earlier rows are not the head of this sweep's order (another seed or bank?)")

    def run(item):
        return prior[item[0]["key"]] if item[0]["key"] in prior else work(item)

    results = [w for w in map(run, settled_free) if w]
    if paired:
        for row in results:
            if row["error"] or row["at"] is not None:
                raise ValueError("unstable complement")
            baseline_pass(args, runs[row["key"]], row)
    alpha_bound = alpha_test = r["alpha"] / 2 if sampling else r["alpha"]

    def gain_test(w, lost):
        return (r["gain_p"](w - lost) if r["gain_p"] else sign_p(w, lost)) <= alpha_test

    wins = losses = 0
    protected = set()
    area_net, failures_left, area_failures_left = {}, 0, {}
    # Runs still to come that could add a win (failures_left) or a loss (passes_left). Against the stored
    # outcome only a stored failure can win and only a stored pass can lose; against the parent's paired
    # continuation, unknown until run, every run can do either.
    passes_left = sum(paired or runs[k]["passed"] for k in keys)
    for k in keys:
        b = runs[k]
        if paired or not b["passed"]:
            failures_left += 1
            area_failures_left[str(b.get("area"))] = area_failures_left.get(str(b.get("area")), 0) + 1
    pool_set = set(pool)
    pool_areas = {}
    for k in pool:
        pool_areas[str(runs[k].get("area"))] = pool_areas.get(str(runs[k].get("area")), 0) + 1
    drawn, broke, planned_n, sample = [], 0, None, None

    def at_sample():
        """The decision at the n-th settled pass of the pool, or None to go on with the rest of the pool."""
        bound = reach_noise.hyper_upper(len(pool), planned_n, broke, alpha_bound)
        counted = losses - broke + bound
        record = dict(pool=len(pool), run=planned_n, broke=broke, bound=bound, alpha_bound=alpha_bound,
                      alpha_test=alpha_test, drawn=list(drawn), unrun=[k for k in pool if k not in begun])
        # Each area: its observed net loss, plus its unrun passes expected to break at its sampled rate.
        estimate = dict(area_net)
        for a, size in pool_areas.items():
            ran = [k for k in drawn if str(runs[k].get("area")) == a]
            lost = sum(1 for k in ran if k in broke_keys)
            estimate[a] = estimate.get(a, 0) + (lost / len(ran) * (size - len(ran)) if ran else 0.0)
        record["area_estimate"] = {a: round(v, 2) for a, v in estimate.items()}
        if wins - counted < r["need"]:
            return None, record, f"net gain {wins} - {counted} counting the bound, needs {r['need']}"
        if not gain_test(wins, counted):
            return None, record, "gain test fails with the bound's losses"
        if len(protected) > r["protected"]:
            return None, record, "a protected family lost a run"
        bad = [a for a, v in estimate.items() if v >= r["area"](a)]
        if bad:
            return None, record, f"area {bad[0]} is estimated to lose too many runs"
        return "advance", record, (f"{broke} of {planned_n} sampled passes broke; at most {bound} of the {len(pool)} "
                                   f"pooled passes break (one-sided {1 - alpha_bound:.3g}); net at least {wins - counted}")

    broke_keys, begun = set(), set()
    stop = None
    # Keep up to --jobs runs in flight, but read their results strictly in queue order, so every stop is
    # the one a one-at-a-time run would make; a stop wastes at most jobs - 1 runs already started. Calls
    # made one at a time missed the provider's prompt cache in every lone probe of December 19, while the
    # stored record, run four at a time, hit it on 684 of 733 calls. A pooled pass starts only once its
    # sample size is known.
    jobs = max(1, int(getattr(args, "jobs", 1) or 1))
    pool_run = ThreadPoolExecutor(jobs)
    flying, started = {}, 0

    def launch(upto):
        nonlocal started
        while started < len(queue) and started < upto:
            if queue[started][0]["key"] in pool_set and planned_n is None:
                return
            begun.add(queue[started][0]["key"])
            flying[started] = pool_run.submit(run, queue[started])
            started += 1

    for i, item in enumerate(queue):
        key = item[0]["key"]
        if key in pool_set and planned_n is None:
            # Stage 1 is over: choose how many pooled passes to run.
            planned_n = reach_noise.sample_size(wins, losses, len(pool), r["need"], alpha_bound, gain_test,
                                               getattr(args, "sample_slack", 0))
            if planned_n is None:
                stop = dict(decision="hold", after=len(results),
                            reason="even with every remaining stored pass run and none broken, the gain test fails")
                break
            note(f"sequential: stage 1 settled with {wins} wins and {losses} losses; sampling {planned_n} of {len(pool)} passes")
            if planned_n == 0:
                decision, sample, why = at_sample()
                if decision:
                    stop = dict(decision="advance", reason=why, after=len(results), sample=sample)
                    break
        launch(i + jobs)
        row = flying.pop(i).result()
        if row is None:
            continue
        results.append(row)
        b = runs[row["key"]]
        area = str(b.get("area"))
        passed = row["status"] == "pass"
        if row["status"] is None or row["error"] or (row.get("parent") or {}).get("error"):
            stop = dict(decision="invalid", after=len(results), reason="unresolved continuation " + key)
            break
        base = baseline_pass(args, b, row)
        if base is None:
            stop = dict(decision="invalid", after=len(results), reason="no parent continuation for " + key)
            break
        if paired:
            failures_left -= 1
            passes_left -= 1
            area_failures_left[area] -= 1
            wins += passed and not base
            losses += base and not passed
            area_net[area] = area_net.get(area, 0) + (base and not passed) - (passed and not base)
            if not passed and stable[b["task"]]:
                protected.add(row["key"])
        elif not b["passed"] and not row.get("repeat"):
            failures_left -= 1
            area_failures_left[area] -= 1
            wins += passed
            area_net[area] = area_net.get(area, 0) - passed
        elif b["passed"]:
            passes_left -= not row.get("repeat")
            losses += not row.get("repeat") and not passed
            area_net[area] = area_net.get(area, 0) + (not passed)
            if not passed and stable[b["task"]]:
                protected.add(row["key"])
            if key in pool_set:
                drawn.append(key)
                broke += not passed
                if not passed:
                    broke_keys.add(key)
        why = reach_noise.settled_hold(wins, losses, failures_left, r["need"], area_net, area_failures_left,
                                       {a: r["area"](a) for a in set(area_net) | set(area_failures_left)},
                                       len(protected), r["protected"])
        # All remaining failures converted and no new losses is the best possible fixed sign test.
        if (not why and r["mode"] == "fixed" and getattr(args, "test", "fixed") == "fixed"
                and sign_p(wins + failures_left, losses) > r["alpha"]):
            why = "even fixing every remaining failure cannot pass the sign test"
        if why:
            stop = dict(decision="hold", reason=why, after=len(results))
            break
        if planned_n and len(drawn) == planned_n and key in pool_set:
            decision, sample, why = at_sample()
            if decision:
                stop = dict(decision="advance", reason=why, after=len(results), sample=sample)
                break
            note(f"sequential: the sample does not settle it ({why}); continuing the rest of the pool")
        if args.early_accept and reach_noise.settled_advance(
                wins, losses, passes_left, r["need"], r["alpha"], lambda w, lost: sign_p(w, lost) if not r["gain_p"] else r["gain_p"](w - lost),
                area_net, {a: r["area"](a) for a in area_net}, len(protected), r["protected"]):
            stop = dict(decision="advance", reason="every reached pass has settled and the rest can only add wins",
                        after=len(results))
            break
    # Runs already started when the decision was made: their tokens are spent, so they are kept and counted.
    for i in sorted(flying):
        row = flying.pop(i).result()
        if row is None:
            continue
        results.append(row)
        if stop and stop.get("sample") and row["key"] in pool_set and row["status"] is not None and not row["error"]:
            # A pass run past the sample: the bound covers it, but a break seen there is counted as seen.
            sample = stop["sample"]
            sample["drawn"].append(row["key"])
            sample["broke"] += row["status"] != "pass"
            sample["bound"] = max(sample["bound"], sample["broke"])
            sample["unrun"] = [k for k in sample["unrun"] if k != row["key"]]
    pool_run.shutdown(wait=True)
    if stop:
        # Reached runs never started: judge reads them as not run, not as failed in the worker.
        stop["not_started"] = [k for k in dict.fromkeys(item[0]["key"] for item in queue) if k not in begun]
    note(f"sequential: {len(results)} of {len(rows)} runs continued; " + (f"stopped: {stop['reason']}" if stop else "ran to the end"))
    return results, stop


def screen(args):
    runs = {r["key"]: r for r in campaign.read(args.bank)["runs"]}
    replay = campaign.read(args.replay)
    rows = [r for r in replay["rows"] if not r["error"]]
    total = len(rows)
    groups = {}
    for r in rows:
        if r["at"] is None:
            continue
        b = runs[r["key"]]
        where = "start" if r["at"] == 0 else b["after"][min(r["at"], len(b["after"])) - 1]
        g = groups.setdefault(where, dict(runs=0, stored_passes=0, stored_failures=0, families=set(), tokens=0))
        g["runs"] += 1
        g["stored_passes"] += b["passed"]
        g["stored_failures"] += not b["passed"]
        g["families"].add(b["task"])
        g["tokens"] += sum(b["tokens"][r["at"]:]) or b["tokens"][-1]
    for g in groups.values():
        g["families"] = len(g["families"])
    areas = {}
    for r in rows:
        if r["at"] is not None:
            b = runs[r["key"]]
            a = areas.setdefault(str(b.get("area")), dict(runs=0, stored_passes=0, stored_failures=0))
            a["runs"] += 1
            a["stored_passes"] += b["passed"]
            a["stored_failures"] += not b["passed"]
    reach = sum(g["runs"] for g in groups.values())
    summary = dict(
        affected_keys={r["key"]: r["at"] for r in rows if r["at"] is not None},
        build=replay["build"], runs=total, errors=len(replay["rows"]) - total, identical=total - reach, reach=reach,
        reach_share=round(reach / total, 4) if total else None,
        most_gain_points=round(100 * sum(g["stored_failures"] for g in groups.values()) / total, 2) if total else None,
        most_loss_points=round(100 * sum(g["stored_passes"] for g in groups.values()) / total, 2) if total else None,
        live_tokens_one_continuation_each=sum(g["tokens"] for g in groups.values()),
        whole_run_tokens_same_runs=sum(sum(runs[r["key"]]["tokens"]) for r in rows),
        resolved_without_model=sum(r["at"] is not None and r.get("status") is not None for r in rows),
        closing_reports_free=sum(len(r.get("free") or []) for r in rows),
        by_situation=groups, by_area=areas,
    )
    campaign.write(args.out, summary)
    print(json.dumps(summary, indent=1, sort_keys=True))


def situation_of(b, at):
    """The state a stored run was in when the candidate's first request differed from it."""
    if at is None:
        return None
    after = b.get("after") or ["unknown"]
    return "start" if at == 0 else after[min(at, len(after)) - 1]


def model_of(plan, args=None):
    """The name noise is calibrated under: one posterior per model, whatever the route."""
    if args is not None and getattr(args, "model", None):
        return args.model
    return (plan.get("solver") or {}).get("model") or plan.get("model") or "unknown"


def rule(args, runs, reached, calibration=None, model=None):
    """The allowances a decision uses. `fixed` is the rule of reach-evaluation-20261218; `posterior` reads
    them from what the parent does by chance from the same states (reach_noise)."""
    n = len(runs)
    need = max(1, round(args.gain * n / 100))
    alpha = args.alpha / max(1, args.decisions)
    if getattr(args, "allowances", "fixed") != "posterior":
        return dict(mode="fixed", need=need, alpha=alpha, gain_p=None,
                    area=lambda a: args.area_loss, protected=args.protected_losses, area_allow=None)
    import reach_noise
    cal = reach_noise.Calibration(calibration)
    bank_runs = list(runs.values())
    post = {s: cal.posterior(model, s, bank_runs) for s in {x[0] for x in reached}}
    gain_p, area_allow, protected = reach_noise.allowances(reached, post, alpha)
    return dict(mode="posterior", need=need, alpha=alpha, gain_p=gain_p, area=lambda a: area_allow.get(a, 1),
                protected=protected, area_allow=area_allow,
                posterior={s: dict(lose=[round(v, 3) for v in p["lose"]], gain=[round(v, 3) for v in p["gain"]])
                           for s, p in post.items()})


def check_pairs(runs, result):
    rows = result["rows"]
    by = {r["key"]: r for r in rows}
    order = result.get("pairing") or {}
    stop = result.get("stop") or {}
    pending = set(stop.get("not_started", []))
    if (set(order) != set(runs) or len(by) != len(rows) or set(by) != set(runs) - pending
            or len({b.get("family", b["task"]) for b in runs.values()}) != len(runs)
            or (pending and (stop.get("decision") != "hold" or not pending <= set(runs)))
            or stop.get("sample") or stop.get("decision") == "advance"):
        raise ValueError("incomplete or duplicate paired assignment")
    for key, row in by.items():
        at, first = order[key]
        if (row.get("error") or row.get("repeat") or row["at"] != at or
                (at is not None and row.get("parent_first") is not first)):
            raise ValueError("paired assignment drift: " + key)
    if sum(r["tokens"] + (r.get("parent") or {}).get("tokens", 0) for r in rows) != result["live_tokens"]:
        raise ValueError("paired charge mismatch")


def tally(runs, result, args=None):
    """Wins, losses and guards from one sweep. A run not yet settled is listed as pending. Each run is
    compared with baseline_pass: the stored outcome, or with --baseline parent its paired parent
    continuation; a run without one is listed as unpaired."""
    paired = getattr(args, "baseline", "stored") == "parent"
    if paired:
        check_pairs(runs, result)
    rows = {r["key"]: r for r in result["rows"] if not r.get("repeat")}
    extra = {}
    for r in result["rows"]:
        if r.get("repeat"):
            extra.setdefault(r["key"], []).append(r)
    stable = {}
    for b in runs.values():
        stable[b["task"]] = stable.get(b["task"], True) and b["passed"]
    t = dict(wins=0, losses=0, areas={}, protected=[], pending=[], broken=[], unpaired=[], reached=[],
             child_tokens=0, child_passes=0, live=0, settled={}, parent_tokens=0, parent_passes=0, pairs=[])
    for key, b in runs.items():
        row = rows.get(key)
        if row is None or row["error"]:
            t["broken"].append(key)
            continue
        more = extra.get(key, [])
        if row["status"] is None or any(r["status"] is None or r["error"] for r in more):
            t["pending"].append(key)
            continue
        passed = row["status"] == "pass"
        base = baseline_pass(args, b, row)
        if base is None:
            t["unpaired"].append(key)
            continue
        if paired:
            twin = row.get("parent") or row
            t["parent_passes"] += base
            t["parent_tokens"] += twin["replayed_tokens"] + twin["tokens"]
            if row["at"] is not None:
                t["pairs"].append(dict(family=b["task"], parent=base, child=passed))
            if not passed and not base and stable[b["task"]]:
                t["protected"].append(key)
        t["settled"][key] = passed
        t["child_tokens"] += row["replayed_tokens"] + row["tokens"]
        t["child_passes"] += passed
        t["live"] += row["tokens"] + sum(r["tokens"] for r in more)
        if row["at"] is not None:
            where = situation_of(b, row["at"])
            for _ in range(1 + len(more) if base else 1):
                t["reached"].append((where, base, str(b.get("area")), bool(stable[b["task"]])))
        failed = (not passed) + sum(r["status"] != "pass" for r in more)
        if passed == base and not failed:
            continue
        a = t["areas"].setdefault(str(b.get("area")), dict(wins=0, losses=0))
        if not base:
            t["wins"] += passed
            a["wins"] += passed
            continue
        t["losses"] += not passed
        a["losses"] += failed
        if failed and stable[b["task"]]:
            t["protected"].append(key)
    return t


def judge(args, runs, result, parent_freed=None, calibration=None, model=None):
    """The whole promotion rule from one sweep. Every part reads the same continuations."""
    if (result.get("stop") or {}).get("decision") == "invalid" or any(
        (row.get("parent") or {}).get("error") for row in result["rows"]
    ):
        raise ValueError("invalid continuation is not a candidate result")
    parent_freed = parent_freed or {}
    if result.get("baseline", "stored") != getattr(args, "baseline", "stored"):
        raise ValueError("changed comparison arm")
    paired = getattr(args, "baseline", "stored") == "parent"
    t = tally(runs, result, args)
    if paired and (t["unpaired"] or t["pending"] or args.allowances != "fixed" or args.test != "fixed"):
        raise ValueError("invalid paired evidence or missing twin")
    r = rule(args, runs, t["reached"], calibration, model)
    parent_tokens = sum(sum(b["tokens"]) - parent_freed.get(k, 0) for k, b in runs.items())
    parent_passes = sum(b["passed"] for b in runs.values())
    if paired:
        parent_tokens, parent_passes = t["parent_tokens"], t["parent_passes"]
    wins, losses, need, alpha = t["wins"], t["losses"], r["need"], r["alpha"]
    stop = result.get("stop") or {}
    early = stop.get("decision") == "advance"
    sample = stop.get("sample")
    not_started = set(stop.get("not_started") or [])
    t["pending"] += [k for k in t["broken"] if k in not_started]
    t["broken"] = [k for k in t["broken"] if k not in not_started]
    if sample:
        # Passes of the pool left unrun count as the losses the bound allows (sequential, --sample-passes),
        # and the gain test uses the half of alpha the bound did not spend.
        unrun = set(sample["unrun"])
        t["pending"] = [k for k in t["pending"] if k not in unrun]
        losses = losses - sample["broke"] + sample["bound"]
        alpha = sample["alpha_test"]
        rows = {x["key"]: x for x in result["rows"] if not x.get("repeat")}
        drawn = [rows[k] for k in sample["drawn"] if k in rows]
        if drawn:
            # Price of an unrun pass: the mean of the drawn ones, each passing at the drawn share.
            share = sum(x["status"] == "pass" for x in drawn) / len(drawn)
            mean = sum(x["replayed_tokens"] + x["tokens"] for x in drawn) / len(drawn)
        else:
            share, mean = 1.0, sum(sum(runs[k]["tokens"]) for k in unrun) / max(1, len(unrun))
        t["child_tokens"] += round(mean * len(unrun))
        t["child_passes"] += share * len(unrun)
    if r["gain_p"] is not None:
        p = r["gain_p"](wins - losses)
    else:
        p = sign_p(wins, losses)
    e = None
    if getattr(args, "test", "fixed") == "e-value":
        import reach_noise
        e = reach_noise.e_sign(wins, losses)
    price = (t["child_tokens"] / t["child_passes"]) if t["child_passes"] else None
    parent_price = parent_tokens / parent_passes if parent_passes else None
    reasons = []
    if stop.get("decision") == "hold":
        reasons.append(f"stopped early: {stop['reason']}")
    if t["broken"]:
        reasons.append(f"{len(t['broken'])} runs missing or failed in the worker")
    if t["unpaired"]:
        reasons.append(f"{len(t['unpaired'])} runs have no parent continuation to compare with")
    if t["pending"] and not (early and all(not runs[k]["passed"] for k in t["pending"])) and stop.get("decision") != "hold":
        reasons.append(f"{len(t['pending'])} reached runs were not continued")
    if wins - losses < need:
        reasons.append(f"net gain {wins - losses} runs, needs {need}")
    if e is not None:
        if e < 1 / alpha:
            reasons.append(f"e-value {e:.4g} below {1 / alpha:.4g}")
    elif p > alpha:
        reasons.append(f"{'chance under the posterior' if r['gain_p'] else 'sign test'} {p:.4g} above {alpha:.4g}")
    for name, a in sorted(t["areas"].items()):
        if a["losses"] - a["wins"] >= r["area"](name):
            reasons.append(f"area {name} lost {a['losses']} and gained {a['wins']}")
    for name, v in sorted(((sample or {}).get("area_estimate") or {}).items()):
        if v >= r["area"](name) and not any(x.startswith(f"area {name} ") for x in reasons):
            reasons.append(f"area {name} is estimated to lose {v} runs net, counting its unrun passes")
    if len(t["protected"]) > r["protected"]:
        reasons.append(f"{len(t['protected'])} losses in families the parent always passed")
    added = None
    if not t["broken"] and not t["pending"] and not t["unpaired"]:
        child_passes, child_tokens = t["child_passes"], t["child_tokens"]
        if price is None:
            reasons.append("no passing run")
        elif parent_price is None:
            reasons.append("no parent pass to price")
        elif args.marginal_price and child_passes > parent_passes:
            # An added pass may cost up to this many of the parent's ordinary passes.
            added = (child_tokens - parent_tokens) / (child_passes - parent_passes)
            if added > args.marginal_price * parent_price:
                reasons.append(f"an added pass costs {added:.0f} tokens, above {args.marginal_price:g} times the parent's {parent_price:.0f}")
        elif price > parent_price * (1 + args.price_rise):
            reasons.append("tokens per passing run rose")
    comparison = {}
    if paired:
        from rrsi.objectives import paired_counts
        counts = paired_counts(t["pairs"] + [dict(family=runs[k]["task"]) for k in not_started], alpha)
        from rrsi.controller import objective_gate
        gate = objective_gate(wins=wins, losses=losses, families=len(runs), alpha=alpha,
                              minimum=args.gain/100, protected_losses=len(t["protected"]),
                              worst_area_loss=max((a["losses"]-a["wins"] for a in t["areas"].values()), default=0),
                              spend=result["live_tokens"], limit=result.get("ceiling", result["live_tokens"]),
                              missing=False, active=bool(t["pairs"]))
        comparison = dict(shadow="hold" if reasons and gate == "nominate" else gate, inherit=False, eligible=counts, evaluation_tokens=result["live_tokens"], parent_tokens=parent_tokens,
                          parent_passes=parent_passes, child_tokens=t["child_tokens"], child_passes=t["child_passes"],
                          complete=not t["pending"], child_live_tokens=t["live"])
        if t["pending"]:
            price = parent_price = None
    return dict(
        **comparison, decision="advance" if not reasons and not paired else "hold", reasons=reasons, runs=len(runs), wins=wins, losses=losses,
        needed_net=need, sample=dict((k, v) for k, v in sample.items() if k not in ("drawn", "unrun")) if sample else None,
        sign_p=round(sign_p(wins, losses), 6), gain_p=round(p, 6), e_value=round(e, 4) if e else None,
        alpha=alpha, allowances=r["mode"], area_allowance=r["area_allow"], protected_allowance=r["protected"],
        posterior=r.get("posterior"), by_area=t["areas"], protected_losses=t["protected"],
        tokens_per_pass=round(price) if price else None, parent_tokens_per_pass=round(parent_price) if parent_price else None,
        tokens_per_added_pass=round(added) if added is not None else None,
        live_tokens=result["live_tokens"] if paired else t["live"], build=result.get("build"), model=model,
        baseline=getattr(args, "baseline", "stored"),
    )


def verify_comparison(bank, path, result, args):
    if result.get("baseline") != "parent":
        return
    from rrsi.objectives import digest, verify
    folder = path.parent
    lock = verify(campaign.read(folder / "comparison.json"), result["protocol"])
    if (lock["bank"] != digest(bank) or lock["assignment"] != result["pairing"]
            or lock["controller"] != digest(Path(__file__)) or lock["ceiling"] != result["ceiling"]
            or lock["options"] != {k: getattr(args, k) for k in DECISION_OPTIONS}):
        raise ValueError("paired comparison lock drift")
    receipts = []
    for row in result["rows"]:
        for side, arm in ((folder, row), (folder / "parent", row.get("parent"))):
            if not arm:
                continue
            evidence = side / "trials" / row["key"] / "observer.json"
            record = verify(campaign.read(evidence), arm["observer"])
            receipts.append(record)
            if (record["status"] != arm["status"] or not record["complete"] or record["attempt"] != arm["attempt_id"]
                    or record["handoff"] != arm["handoff"]
                    or sum(e["charge"] for e in record["events"]) != arm["tokens"]):
                raise ValueError("observer drift")
    from rrsi.objectives import resource_report
    return resource_report(receipts)


def decide(args):
    runs = {r["key"]: r for r in campaign.read(args.bank)["runs"]}
    result = campaign.read(args.result)
    usage = verify_comparison(args.bank, args.result, result, args)
    parent_freed = {}
    if args.parent_replay:
        parent_freed = {r["key"]: r.get("freed_tokens", 0) for r in campaign.read(args.parent_replay)["rows"]}
    model = args.model or result.get("model")
    verdict = judge(args, runs, result, parent_freed, args.calibration, model)
    if usage:
        verdict["usage"] = usage
    campaign.write(args.out, verdict)
    if args.lineage:
        lineage = campaign.read(args.lineage) if args.lineage.is_file() else dict(generations=[])
        lineage["generations"].append(dict(
            generation=len(lineage["generations"]) + 1, bank=str(args.bank.resolve()), result=str(args.result.resolve()),
            parent_replay=str(args.parent_replay.resolve()) if args.parent_replay else None, verdict=str(args.out.resolve()),
            decision=verdict["decision"], build=verdict["build"], model=model,
            options={k: getattr(args, k) for k in DECISION_OPTIONS}))
        campaign.write(args.lineage, lineage)
    print(json.dumps(verdict, indent=1, sort_keys=True))


DECISION_OPTIONS = ("gain", "alpha", "decisions", "area_loss", "protected_losses", "price_rise", "marginal_price",
                    "allowances", "test", "baseline")


def calibrate(args):
    """Fold paired parent continuations, or an unchanged-harness control sweep, into the model's posteriors."""
    import reach_noise
    runs = {r["key"]: r for r in campaign.read(args.bank)["runs"]}
    result = campaign.read(args.result)
    cal = reach_noise.Calibration(args.calibration)
    model = args.model or result.get("model")
    if not model:
        sys.exit("name the model with --model: the sweep does not say")
    added = seen = 0
    where = str(args.result.resolve())
    for row in result["rows"]:
        b = runs.get(row["key"])
        if b is None:
            continue
        if args.control:
            if row["error"] or row["status"] is None or row["at"] is None or row.get("repeat"):
                continue
            now, at = row["status"] == "pass", row["at"]
        else:
            pair = row.get("parent")
            if not pair or pair.get("error") or pair.get("status") is None:
                continue
            now, at = pair["status"] == "pass", pair["at"]
        seen += 1
        added += cal.observe(model, f"{where}:{row['key']}:{row.get('repeat', 0)}", situation_of(b, at),
                             b["passed"], now, list(runs.values()))
    cal.save()
    summary = {}
    for s in sorted(cal.model(model)["situations"]):
        post = cal.posterior(model, s)
        summary[s] = dict(lose_mean=round(post["lose"][0] / sum(post["lose"]), 3),
                          gain_mean=round(post["gain"][0] / sum(post["gain"]), 3),
                          lose_width=round(cal.width(model, s, stored_pass=True), 3),
                          gain_width=round(cal.width(model, s, stored_pass=False), 3),
                          pair_chance_pass=round(cal.pair_chance(model, s, stored_pass=True), 3),
                          pair_chance_fail=round(cal.pair_chance(model, s, stored_pass=False), 3))
    cal.save()
    note(f"{model}: {added} new observations of {seen} paired runs")
    print(json.dumps(summary, indent=1, sort_keys=True))


def redecide(args):
    """Re-make every decision in a lineage from its stored continuations under the current posteriors, at
    zero tokens. The first advance that no longer holds rolls the lineage back to the parent before it:
    everything accepted later was built on it."""
    lineage = campaign.read(args.lineage)
    changed, parent, broken_at = [], None, None
    for g in lineage["generations"]:
        opts = argparse.Namespace(**g["options"])
        runs = {r["key"]: r for r in campaign.read(Path(g["bank"]))["runs"]}
        freed = {}
        if g.get("parent_replay"):
            freed = {r["key"]: r.get("freed_tokens", 0) for r in campaign.read(Path(g["parent_replay"]))["rows"]}
        result = campaign.read(Path(g["result"]))
        verify_comparison(Path(g["bank"]), Path(g["result"]), result, opts)
        v = judge(opts, runs, result, freed, args.calibration, g["model"])
        if v["decision"] != g["decision"]:
            changed.append(dict(generation=g["generation"], was=g["decision"], now=v["decision"], reasons=v["reasons"]))
        if broken_at is None and g["decision"] == "advance":
            if v["decision"] == "advance":
                parent = g["build"]
            else:
                broken_at = g["generation"]
        g["redecided"] = dict(decision=v["decision"], reasons=v["reasons"], at=time.strftime("%Y-%m-%d %H:%M:%S"))
    lineage["current_parent"] = parent
    lineage["rolled_back_at"] = broken_at
    if broken_at is not None:
        lineage.setdefault("rollbacks", []).append(dict(
            generation=broken_at, at=time.strftime("%Y-%m-%d %H:%M:%S"),
            reason=next(c["reasons"] for c in changed if c["generation"] == broken_at)))
    campaign.write(args.lineage, lineage)
    print(json.dumps(dict(changed=changed, current_parent=parent, rolled_back_at=broken_at), indent=1))


MARKS = ("[POST_EDIT_CHECK]", "[VIOLATION]", "[STOP_GATE]", "status=ERROR", "status=DENIED", "[exit code 0]")


def parts(req):
    """One request cut into the pieces the harness wrote, in order: (kind, where, text)."""
    prompt = req["prompt"]
    head, mark, tail = prompt.partition("\n## Conversation")
    out = []
    for block in re.split(r"(?m)^(?=## )", head):
        if block.strip():
            out.append((block.split("\n", 1)[0].strip("# ").lower(), "", block))
    if mark:
        talk, closing, answer = tail.partition("\n## The message to answer")
        for chunk in re.split(r"(?m)^(?=### Turn \d+ \[)", talk):
            m = re.match(r"### Turn (\d+) \[(\w+)\]", chunk)
            if not m:
                continue
            turn, who = m.group(1), m.group(2)
            if who == "TOOL_RESULTS":
                pieces = re.split(r"(?=\[TOOL_RESULT id=)", chunk)
                out.append(("tool results heading", f"turn {turn}", pieces[0]))
                for piece in pieces[1:]:
                    name = re.match(r"\[TOOL_RESULT id=\S+ name=(\w+)", piece)
                    out.append(("result of " + (name.group(1) if name else "a tool"), f"turn {turn}", piece))
            elif who == "USER" and "[STOP_GATE]" in chunk:
                out.append(("stop gate message", f"turn {turn}", chunk))
            else:
                out.append((who.lower() + " turn", f"turn {turn}", chunk))
        if closing:
            out.append(("the message to answer", "", answer))
    for name, text in sorted(req.get("files", {}).items()):
        out.append(("workspace file", name, text))
    return out


def difference(args):
    """For each run the candidate changed, the first piece of its request that differs from the parent's."""
    parent = args.parent.resolve()
    child = args.candidate.resolve()
    name = "continue.json" if (child / "continue.json").is_file() else "replay.json"
    rows, groups = [], {}
    for row in campaign.read(child / name)["rows"]:
        if row["at"] is None or row.get("repeat"):
            continue
        k, key = row["at"], row["key"]
        old = parent / "trials" / key / f"request-{k}.json"
        new = child / "trials" / key / f"request-{k}.json"
        item = dict(key=key, at=k, why=row["why"], settled=row["status"], removed=[], added=[], lines=[])
        if not new.is_file():
            # The candidate's run ended where the parent's went on: describe what the parent was answering.
            talk = [p for p in parts(campaign.read(old)) if p[1].startswith("turn")] if old.is_file() else []
            item["kind"] = "the run ended; the parent went on after " + (talk[-1][0] if talk else "its last reply")
        elif not old.is_file():
            talk = [p for p in parts(campaign.read(new)) if p[1].startswith("turn")]
            item["kind"] = "a new request; the parent's run had ended, after " + (talk[-1][0] if talk else "the first request")
        else:
            a, b = parts(campaign.read(old)), parts(campaign.read(new))
            n = next((i for i in range(min(len(a), len(b))) if a[i] != b[i]), min(len(a), len(b)))
            if n == len(a) == len(b):
                # Every named piece is equal: the change is in the text between them or outside the prompt.
                old_req, new_req = campaign.read(old), campaign.read(new)
                item["kind"], item["where"] = "prompt text between the pieces changed", ""
                before, after = old_req["prompt"], new_req["prompt"]
                if before == after:
                    item["kind"] = "request changed outside the prompt and files"
                    before, after = (json.dumps({k: v for k, v in r.items() if k not in ("prompt", "files")}, sort_keys=True, indent=1)
                                     for r in (old_req, new_req))
            elif n < len(a) and n < len(b) and a[n][0] == b[n][0]:
                item["kind"], item["where"] = b[n][0] + " changed", b[n][1]
                before, after = a[n][2], b[n][2]
            elif n < len(b) and (n >= len(a) or len(b) > len(a)):
                item["kind"], item["where"] = b[n][0] + " added", b[n][1]
                before, after = "", b[n][2]
            else:
                item["kind"], item["where"] = a[n][0] + " removed", a[n][1]
                before, after = a[n][2], ""
            item["removed"] = [m for m in MARKS if m in before and m not in after]
            item["added"] = [m for m in MARKS if m in after and m not in before]
            diff = difflib.unified_diff(before.splitlines(), after.splitlines(), lineterm="", n=0)
            item["lines"] = [x[:200] for x in diff if not x.startswith(("---", "+++", "@@"))][:args.lines]
        rows.append(item)
        label = item["kind"] + ("; gone: " + " ".join(item["removed"]) if item["removed"] else "") + (
            "; new: " + " ".join(item["added"]) if item["added"] else "")
        g = groups.setdefault(label, dict(runs=0, settled_without_model=0, example=None))
        g["runs"] += 1
        g["settled_without_model"] += item["settled"] is not None
        if g["example"] is None and item["lines"]:
            g["example"] = dict(key=key, at=k, where=item.get("where"), lines=item["lines"])
    campaign.write(args.out, dict(parent=str(parent), candidate=str(child), runs=len(rows), groups=groups, rows=rows))
    print(f"{len(rows)} runs changed")
    for label, g in sorted(groups.items(), key=lambda x: -x[1]["runs"]):
        print(f"{g['runs']:4d} runs ({g['settled_without_model']} settled without the model): {label}")
        if g["example"]:
            print(f"       example {g['example']['key']} call {g['example']['at']} {g['example']['where'] or ''}")
            for line in g["example"]["lines"]:
                print("       " + line)


def inherit(args):
    """The accepted build's own record, so the next candidate is replayed against it with no baseline run."""
    inventory = args.inventory.resolve()
    source = args.sweep.resolve()
    out = args.out.resolve()
    name = "continue.json" if (source / "continue.json").is_file() else "replay.json"
    result = campaign.read(source / name)
    if result.get("baseline") == "parent":
        raise ValueError("shadow comparison has no inheritance authority")
    by = {r["key"]: r for r in result["rows"] if not r.get("repeat")}
    plan, _, rows = stored(inventory)
    (out / "trials").mkdir(parents=True)
    ledger, replaced = [], 0
    for entry, folder, use in rows:
        key = entry["key"]
        row = by.get(key)
        if row is None or row["error"] or row["status"] is None:
            raise SystemExit(f"{key} has no settled result in the sweep")
        dest = out / "trials" / key
        if row["at"] is None and not row["free"] and not kernel(plan):
            os.symlink(folder, dest)
            ledger.append(entry)
            continue
        made = source / "trials" / key
        if kernel(plan):
            import callrecord
            shutil.copytree(made, dest, symlinks=True)
            records = callrecord.load(dest)
            for r in records:
                r.pop("replayed", None)
                campaign.write(dest / f"call-{r['k']}.json", r)
            if not (dest / "submission").is_dir() and (folder / "submission").is_dir():
                shutil.copytree(folder / "submission", dest / "submission")
            ledger.append(dict(entry, status=row["status"], passed=row["status"] == "pass", calls=len(records),
                               tokens=sum(callrecord.whole(r) for r in records), handoff=row["handoff"]))
            replaced += row["at"] is not None or bool(row["free"])
            continue
        calls = row["matched"] + row["calls"]
        lines = [x for x in (made / "usage.jsonl").read_text().splitlines() if x.strip()] if (made / "usage.jsonl").is_file() else []
        if len(lines) != calls or any(not (made / f"cli-{k}.json").is_file() for k in range(calls)):
            raise SystemExit(f"{key} was swept without its full record; run the sweep with --record")
        if not (made / "submission").is_dir():
            raise SystemExit(f"{key} has no saved submission")
        shutil.copytree(made, dest, symlinks=True)
        tokens = row["replayed_tokens"] + row["tokens"]
        ledger.append(dict(entry, status=row["status"], passed=row["status"] == "pass", calls=calls,
                           tokens=tokens, observed_tokens=tokens, handoff=row["handoff"]))
        replaced += 1
    build = result["build"]
    binary = build if kernel(plan) else dict(binary=build["binary"], sha256=build["sha256"])
    campaign.write(out / "plan.json", dict(plan, binary=binary,
                                           reach=dict(build=build, parent=str(inventory), sweep=str(source))))
    campaign.write(out / "ledger.json", ledger)
    note(f"{len(ledger)} runs in the new record, {replaced} replaced by the accepted build's own")


def decision_options(p):
    p.add_argument("--gain", type=float, default=2.0, help="smallest net gain worth inheriting, in points of all runs")
    p.add_argument("--alpha", type=float, default=0.05)
    p.add_argument("--decisions", type=int, default=1, help="planned decisions sharing the error allowance")
    p.add_argument("--area-loss", type=int, default=2, help="net lost runs in one area that hold the candidate (fixed)")
    p.add_argument("--protected-losses", type=int, default=0, help="losses allowed in families the parent always passed (fixed)")
    p.add_argument("--price-rise", type=float, default=0.0, help="allowed rise in tokens per passing run (old rule)")
    p.add_argument("--marginal-price", type=float, default=2.0,
                   help="an added pass may cost this many of the parent's passes; 0 uses the old rule")
    p.add_argument("--allowances", choices=("fixed", "posterior"), default="fixed",
                   help="posterior reads the gain test and the area and protected allowances from --calibration")
    p.add_argument("--test", choices=("fixed", "e-value"), default="fixed", help="gain test (fixed: sign test or posterior)")
    p.add_argument("--calibration", type=Path, help="calibration.json kept by `calibrate`")
    p.add_argument("--model", help="model the noise belongs to; default the sweep's")
    p.add_argument("--baseline", choices=("stored", "parent"), default="stored",
                   help="what each continued run is compared with: the stored outcome, or the parent continued "
                        "from the same state (needs --pair-parent 1; for banks rebuilt by reach_derive.py)")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="action", required=True)
    p = sub.add_parser("bank")
    p.add_argument("inventory", type=Path)
    p.add_argument("out", type=Path)
    for name in ("replay", "continue"):
        p = sub.add_parser(name)
        p.add_argument("inventory", type=Path)
        p.add_argument("out", type=Path)
        p.add_argument("--binary", help="harness executable; default is the inventory's own")
        p.add_argument("--profile", help="kernel route: the build's turn profile")
        p.add_argument("--rig-arg", action="append", help="extra harness flag, repeatable")
        p.add_argument("--mount", action="append", help="HOST:INSIDE read-only file for the worker, repeatable")
        p.add_argument("--keys", help="comma-separated stored attempts")
        p.add_argument("--limit", type=int)
        p.add_argument("--jobs", type=int, default=4)
        p.add_argument("--force-at", type=int, help="treat this call as differing even when it matches (unchanged-harness control)")
        p.add_argument("--keep-requests", action="store_true", help="save each matching request, to see what a call is made of")
        p.add_argument("--free-close", action="store_true", help="answer a request that only asks for the closing report without the model")
        p.add_argument("--record", action="store_true", help="save every reply and usage line, as inherit needs")
        if name == "continue":
            p.add_argument("--max-tokens", type=int, required=True, help="hard ceiling on live tokens for the whole sweep")
            p.add_argument("--parent-replay", type=Path, help="verified unchanged parent replay for fresh pairing")
            p.add_argument("--pass-repeats", type=int, default=1, help="continuations of each reached run the parent passed")
            p.add_argument("--seed", help="kernel route: base of the per-call sampling seeds; paired runs share it")
            p.add_argument("--bank", type=Path, help="bank.json of the inventory; needed by --pair-parent and --sequential")
            p.add_argument("--pair-parent", help="chance of also continuing the parent from each reached state: "
                           "a number, or 'auto' to read it per situation from --calibration")
            p.add_argument("--sequential", type=Path, metavar="REPLAY",
                           help="the candidate's replay.json: run the reached runs that decide most first and stop "
                                "once no remaining outcome can change the decision")
            p.add_argument("--early-accept", action="store_true",
                           help="with --sequential, advance once every reached stored pass has settled and the "
                                "rule already holds: the stored failures left can only add wins")
            p.add_argument("--sample-passes", action="store_true",
                           help="with --sequential, run every stored failure and protected pass, then only a random "
                                "sample of the other reached passes, sized after the failures, and bound the rest")
            p.add_argument("--sample-protected", action="store_true",
                           help="with --sample-passes, sample the protected passes too: a loss among them is then "
                                "bounded, not ruled out (weakens the zero-loss guard; the owner's choice)")
            p.add_argument("--resume", type=Path, metavar="CONTINUE",
                           help="with --sequential, an earlier continue.json of this candidate that stopped too "
                                "soon: its rows count again in order and the sweep goes on after them; "
                                "--max-tokens covers only the new runs")
            p.add_argument("--sample-slack", type=int, default=0,
                           help="size the sample so that this many sampled passes may break and it still advances")
            decision_options(p)
    p = sub.add_parser("screen")
    p.add_argument("bank", type=Path)
    p.add_argument("replay", type=Path)
    p.add_argument("out", type=Path)
    p = sub.add_parser("decide")
    p.add_argument("bank", type=Path)
    p.add_argument("result", type=Path, help="continue.json, or a replay.json in which every reached run settled without the model")
    p.add_argument("out", type=Path)
    p.add_argument("--parent-replay", type=Path, help="the parent's own replay under the same options, for a like-for-like price")
    p.add_argument("--lineage", type=Path, help="append this decision to a lineage file that redecide re-makes")
    decision_options(p)
    p = sub.add_parser("calibrate")
    p.add_argument("bank", type=Path)
    p.add_argument("result", type=Path, help="continue.json with paired parent continuations, or a control sweep")
    p.add_argument("calibration", type=Path)
    p.add_argument("--model", help="model the noise belongs to; default the sweep's")
    p.add_argument("--control", action="store_true", help="the sweep is the unchanged parent forced live (--force-at)")
    p = sub.add_parser("redecide")
    p.add_argument("lineage", type=Path)
    p.add_argument("calibration", type=Path)
    p = sub.add_parser("inherit")
    p.add_argument("inventory", type=Path)
    p.add_argument("sweep", type=Path, help="folder of a continue or replay run made with --record")
    p.add_argument("out", type=Path)
    p = sub.add_parser("difference")
    p.add_argument("parent", type=Path, help="a replay of the parent's record made with --keep-requests")
    p.add_argument("candidate", type=Path, help="the candidate's replay or continue folder, made with --keep-requests")
    p.add_argument("out", type=Path)
    p.add_argument("--lines", type=int, default=12, help="changed lines kept per run")
    args = ap.parse_args()
    if args.action == "difference":
        return difference(args)
    if args.action == "decide":
        return decide(args)
    if args.action == "calibrate":
        return calibrate(args)
    if args.action == "redecide":
        return redecide(args)
    if args.action == "inherit":
        return inherit(args)
    if args.action == "bank":
        bank(args.inventory.resolve(), args.out.resolve())
    elif args.action == "replay":
        sweep(args)
    elif args.action == "continue":
        plan = campaign.read(args.inventory.resolve() / "plan.json")
        if kernel(plan):
            import reach_kernel
            with reach_kernel.desktop():
                sweep(args, live=True)
        else:
            sweep(args, live=study.Broker())
    else:
        screen(args)


if __name__ == "__main__":
    main()
