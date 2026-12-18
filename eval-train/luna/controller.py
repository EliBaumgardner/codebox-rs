"""A development run owns one directory. Reservations are never retried."""

import concurrent.futures as cf
from collections import Counter
from pathlib import Path
import shutil
import tempfile
import threading
import time

from eval_suite import campaign, workers
from . import protocol, provider
from .report import evidence_hash


def _control(plan, task, output):
    from check_luna_panel import qualify as check_case

    row = check_case(Path(plan["root"]), task, output, image=plan["image"])
    if not row["qualified"]:
        raise ValueError(task["id"] + " failed isolated controls")
    return task["id"]


def qualify(plan, out):
    protocol.check_frozen(plan)
    root = out / "controls"
    root.mkdir()
    with cf.ThreadPoolExecutor(plan["jobs"]) as pool:
        checked = list(pool.map(lambda task: _control(plan, task, root), plan["tasks"]))
    protocol.check_frozen(plan)
    campaign.write(
        out / "qualification.json",
        dict(
            plan=campaign.fingerprint(plan),
            tasks=checked,
            digest=campaign.fingerprint(workers.files(root)),
        ),
    )


def grade(config, task, tree, before, evidence):
    try:
        edits = workers.changed(before, workers.files(tree))
    except ValueError:
        return "violation", []
    if not set(edits) <= set(task["editable"]):
        return "violation", edits
    status, edits = workers.verify(config, task, tree, before, evidence)
    if status in ("pass", "fail", "example_timeout", "hidden_timeout"):
        again = workers.grade(config, task, evidence / "submission", evidence / "regrade.log")
        if status == again and status in ("example_timeout", "hidden_timeout"):
            campaign.write(evidence / "timeout.json", dict(
                stage=status, seconds=config["panel_test_seconds"], confirmations=2
            ))
            status = "fail"
        elif status != again:
            if config.get("paired_protocol") and {status, again} == {"pass", "fail"}:
                # Under this prospective rule a reproducible build followed by
                # a specific behavioral counterexample fails the invariant.
                failure = evidence / ("verifier.log" if status == "fail" else "regrade.log")
                valid = any(
                    ("check.cpp:" in line or "example.cpp:" in line) and " failed: " in line
                    for line in failure.read_text(errors="replace").splitlines()
                )
                campaign.write(
                    evidence / "disagreement.json", dict(first=status, second=again, behavior=valid)
                )
                status = "fail" if valid else "invalid"
            else:
                status = "invalid"
    return status, edits


def completion(output):
    try:
        data = campaign.read(output)
        if data.get("stop_findings"):
            return "held"
        outcome = data.get("response_outcome")
        if outcome is not None:
            return outcome if isinstance(outcome, str) else "handoff"
        return "answered" if data.get("response") else "unanswered"
    except (OSError, AttributeError, ValueError):
        return "unparseable"


def trial(plan, task, arm, evidence, timeout, send=provider.post):
    start = time.monotonic()
    config = dict(plan, timeout=timeout, endpoint="controller")
    meter = provider.Meter(evidence, config, send=send)
    status, handoff, edits = "invalid", None, []
    reason = None
    try:
        folder = Path(task["folder"])
        if campaign.fingerprint(workers.files(folder)) != task["sha256"]:
            raise ValueError("task changed")
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            tree = work / "project"
            shutil.copytree(folder / "workspace", tree)
            before = workers.files(tree)
            question = provider.prompt(task, tree)
            if arm == "B":
                result = provider.direct(meter, question, tree, task["editable"], evidence)
                handoff = result["handoff"]
            else:
                result = workers.solve(
                    config,
                    plan["binary"],
                    work,
                    [question + "\nEdit the files in this workspace and report your result."],
                    evidence,
                    controller_meter=meter,
                )
                output = evidence / "output.jsonl"
                handoff = completion(output)
                trace = result["trace_tokens"]
                if result["status"] == "ok" and handoff == "unparseable":
                    raise ValueError("invalid handoff record")
                if result["status"] == "ok" and trace != meter.spent:
                    raise ValueError("trace and meter disagree")
            status = result["status"]
            if status == "ok":
                status, edits = grade(config, task, tree, before, evidence)
    except Exception as exc:
        status = (
            "limit"
            if meter.blocked == "limit"
            else "timeout"
            if isinstance(exc, TimeoutError)
            else "invalid"
        )
        reason = type(exc).__name__
        if exc.__class__ is ValueError and str(exc) in (
            "task changed",
            "trace and meter disagree",
            "usage, completion, model or effort mismatch",
        ):
            reason = str(exc)
    if not meter.records or meter.pending:
        if status not in ("timeout", "limit"):
            status = "invalid"
    return dict(
        status=status,
        passed=status == "pass",
        edits=edits,
        handoff=handoff,
        reason=reason,
        revision=meter.revision,
        calls=len(meter.records),
        observed_tokens=meter.spent,
        tokens=None if meter.pending or not meter.records else meter.spent,
        seconds=round(time.monotonic() - start, 3),
    )


def delivery(plan, root, send=provider.post, *, execute=None):
    """Both routes must submit a known, unscored repair through the real grader."""
    root.mkdir()
    folder = root / "probe"
    workspace = folder / "workspace"
    workspace.mkdir(parents=True)
    (folder / "hidden").mkdir()
    (workspace / "answer.hpp").write_text("int twice(int n) { return n; }\n")
    (workspace / "example.cpp").write_text(
        '#include "answer.hpp"\nint main(){return twice(3)!=6;}\n'
    )
    (workspace / "check.sh").write_text(
        'd=$(mktemp -d) && g++ -std=c++20 example.cpp -o "$d/check" && "$d/check"\n'
    )
    (folder / "hidden" / "probe.cpp").write_text(
        '#include "answer.hpp"\nint main(){return twice(-4)!=-8;}\n'
    )
    task = dict(
        folder=str(folder),
        editable=["answer.hpp"],
        prompt="Fix twice(int n) to return twice n. Preserve its signature. Assume the product fits int. Run the visible example with sh check.sh if tools are available.",
        test_command="sh check.sh && g++ -std=c++20 probe.cpp -o /tmp/probe && /tmp/probe",
        forbidden_modified_paths=["example.cpp", "check.sh"],
        sha256=campaign.fingerprint(workers.files(folder)),
    )
    revision = None
    for arm in ("B", "A"):
        dest = root / arm
        dest.mkdir()
        args = (dict(plan, revision=revision), task, arm, dest, plan["timeout"])
        result = execute(*args) if execute else trial(*args, send=send)
        campaign.write(dest / "result.json", result)
        if not result["passed"] or result["handoff"] not in ("answered", "returned"):
            raise ValueError("delivery probe failed for " + arm)
        revision = result["revision"]
    return revision


def run_study(plan, out, execute=trial, clock=time.monotonic):
    """The initial twelve triples are part of block one. Each triple runs in order."""
    root = out / "trials"
    root.mkdir()
    start = clock()
    stop = threading.Event()
    lock = threading.Lock()
    failures = Counter()
    reasons = []
    tasks = {t["id"]: t for t in plan["tasks"]}
    rows = {}

    def halt(why):
        with lock:
            if why not in reasons:
                reasons.append(why)
            stop.set()

    def triple(group):
        for slot in group:
            if stop.is_set():
                return
            remaining = plan["wall_seconds"] - (clock() - start)
            if remaining < plan["timeout"]:
                halt("insufficient time for a full attempt")
                return
            dest = root / slot["key"]
            dest.mkdir()
            campaign.write(dest / "reservation.json", slot)
            result = execute(plan, tasks[slot["task"]], slot["arm"], dest, plan["timeout"])
            row = dict(**slot, **result)
            campaign.write(dest / "result.json", row)
            campaign.write(dest / "receipt.json", evidence_hash(dest))
            with lock:
                rows[slot["key"]] = row
                repeated = False
                # Missing edits on unrelated problems are valid observations.
                # Two unchanged sessions blocked on the same job merit inspection.
                if row["status"] == "missing_edit" and slot["arm"] != "B":
                    key = (slot["task"], str(row.get("handoff")))
                    failures[key] += 1
                    repeated = failures[key] >= 2
            if row["status"] not in ("pass", "fail", "missing_edit") or row["tokens"] is None:
                halt("unusable or incomplete evidence")
            elif repeated:
                halt("repeated missing edit with same outcome for " + slot["task"])

    def batch(pool, slots):
        for _ in pool.map(triple, [slots[i : i + 3] for i in range(0, len(slots), 3)]):
            pass

    queue = plan["schedule"]
    projected = None
    with cf.ThreadPoolExecutor(plan["jobs"]) as pool:
        batch(pool, queue[:36])
        if not stop.is_set():
            projected = (clock() - start) * len(queue) / 36
            if projected > plan["wall_seconds"]:
                halt("projected runtime exceeds ceiling")
        if not stop.is_set():
            batch(pool, queue[36:144])
        if not stop.is_set():
            copies = [r for r in rows.values() if r["arm"] != "B"]
            wins = Counter(r["task"] for r in copies if r["passed"])
            if 2 not in wins.values() or not any(r["status"] == "fail" for r in copies):
                halt("first block lacks matched strengths or graded errors")
        for offset in (144, 288):
            if not stop.is_set():
                batch(pool, queue[offset : offset + 144])
    if clock() - start > plan["wall_seconds"]:
        halt("wall time exceeded")
    campaign.write(
        out / "execution.json",
        dict(reasons=reasons, projection_seconds=projected, seconds=clock() - start),
    )
