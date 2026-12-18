"""Retrospective opportunity on exposed final edits. No access to hidden test content."""

from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import sys
import time

from eval_suite import workers
from luna import public_review
from promotion.common import digest, read, write, fingerprint
from rrsi import qualification


def public_trace(path):
    seen = False
    stale = False
    data = [json.loads(s) for s in path.read_text().splitlines()]
    for record in data:
        calls = record.get("tool_calls") or []
        if not calls:
            continue
        if seen and any(x["name"] in ("edit_file", "write_file", "edit", "write") for x in calls):
            stale = True
        tail = calls[-1]
        if tail["name"] != "run_shell" or tail["arguments"] != {"command": "sh check.sh"}:
            continue
        found = [r for r in record.get("observations", []) if r["call_id"] == tail["id"]]
        if len(found) == 1 and found[0]["content"] == "example completed\n[exit code 0]":
            seen = True
    return seen, stale


def inspect(job):
    task, folder = job
    seen, stale = public_trace(folder / "trace.jsonl")
    root = Path(task["folder"]) / "workspace"
    edit = task["editable"]
    base = workers.files(root)
    cand = workers.files(folder / "submission")
    if set(base) != set(cand) or not set(workers.changed(base, cand)) <= set(edit):
        raise ValueError("public files changed")
    initial = {k: (root / k).read_text() for k in base}
    files = {k: (folder / "submission" / k).read_text() for k in cand}
    if not seen or initial == files:
        return dict(status="no public signal", flag=False, stale=stale)
    before = {k: initial[k] for k in edit}
    begin = time.monotonic()
    result = public_review.measure(public_review.IMAGE, files, before)
    return dict(
        status=result["status"],
        flag=bool(public_review.note(result)),
        stale=stale,
        ms=round((time.monotonic() - begin) * 1000),
        measured=result.get("measured", 0),
        lines=sum(map(len, result.get("unexecuted", {}).values())),
    )


def run(root, control, out):
    plan = root / "paired.json"
    ledger = root / "paired-ledger.json"
    if (
        digest(plan) != qualification.INPUTS["protocol"]
        or digest(ledger) != qualification.INPUTS["ledger"]
    ):
        raise ValueError("different archive")
    tasks = {t["id"]: t for t in read(plan)["tasks"]}
    rows = [r for r in read(ledger) if r["arm"] == "new" and r["status"] != "unrun"]
    if len(rows) != 144 or any(t["split"] != "evolve" for t in tasks.values()):
        raise ValueError("exposed work only")
    out.mkdir()
    write(
        out / "design.json",
        dict(
            ledger=digest(ledger),
            control=digest(control),
            audit=digest(Path(__file__)),
            module=digest(Path(public_review.__file__)),
            source=digest(plan),
            n=len(rows),
            question="Can unexecuted changed lines focus review after public success? Count all exposed misses and passes flagged. No recovery credit. Separate later edits and held handoffs.",
            falsifier="If comparable fractions of successes and misses are flagged, reject as a standalone selector. Require 22 net recoveries in 144 for a 15 point gain on this archive alone.",
        ),
    )
    jobs = [(tasks[r["task"]], root / "trials" / r["key"]) for r in rows]
    with ThreadPoolExecutor(max_workers=4) as workers_pool:
        observations = list(workers_pool.map(inspect, jobs))
    write(out / "coverage.json", observations)
    held = read(control)["scores"]["downgraded"]["adapter"]
    counts = Counter()
    for r, c in zip(rows, observations, strict=True):
        outcome = "pass" if r["passed"] and r["key"] not in held else "miss"
        counts[outcome] += 1
        counts[outcome + "/" + c["status"]] += 1
        if c["flag"]:
            counts[outcome + "/flag"] += 1
            if not c["stale"]:
                counts[outcome + "/stable"] += 1
            if r["handoff"] == "answered":
                counts[outcome + "/answered"] += 1
    if counts["pass"] != 111:
        raise ValueError("score mismatch")
    report = dict(
        live_search=False,
        production=False,
        scope="exposed saved submissions only",
        counts=counts,
        source=fingerprint(observations),
        wall_ms=sum(c.get("ms", 0) for c in observations),
    )
    write(out / "summary.json", report)
    print(report)


if __name__ == "__main__":
    run(*map(Path, sys.argv[1:]))
