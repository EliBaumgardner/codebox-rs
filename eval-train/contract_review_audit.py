"""Check public examples on exposed archive submissions and public starter controls."""

from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import sys
import time

from eval_suite import workers
from luna import contract_review as cr
from promotion.common import digest, read, write, fingerprint
from public_review_audit import public_trace
from rrsi import qualification


def snapshot(folder):
    return {f: (folder / f).read_text() for f in workers.files(folder)}


def exercise(item):
    files, spec = item
    start = time.monotonic()
    result = cr.check(cr.IMAGE, files, spec)
    return dict(result, elapsed_ms=round(1000 * (time.monotonic() - start)))


def run(root, control, examples, out):
    if (
        digest(root / "paired.json") != qualification.INPUTS["protocol"]
        or digest(root / "paired-ledger.json") != qualification.INPUTS["ledger"]
    ):
        raise ValueError("exposed archive required")
    out.mkdir()
    labels = read(examples / "labels.json")
    tasks = {t["id"]: t for t in read(root / "paired.json")["tasks"]}
    specs = {}
    jobs = []
    for key, failures in labels.items():
        t = tasks[key]
        if t["split"] != "evolve":
            raise ValueError("development only")
        folder = Path(t["folder"])
        base = snapshot(folder / "workspace")
        spec = dict(
            workspace=fingerprint(base),
            source=(examples / (key + ".cpp")).read_text(),
            failures=failures,
        )
        cr.validate(spec)
        specs[key] = spec
        correct = snapshot(folder / "solution")
        if set(correct) != set(t["editable"]):
            raise ValueError("reference file mismatch")
        jobs.extend([(base, spec), ({**base, **correct}, spec)])
    write(
        out / "plan.json",
        dict(
            code=digest(Path(__file__)),
            module=digest(Path(cr.__file__)),
            examples=fingerprint(specs),
            control=digest(control),
            question="Does an independently specified public behavior identify a reproducible failure where a public example was green? All six exposed families were selected after failure review. Exclude unreliable checks. No claim of repair or transfer.",
        ),
    )
    with ThreadPoolExecutor(max_workers=4) as pool:
        controls = list(pool.map(exercise, jobs))
        write(out / "controls.json", controls)
        qualified = {
            key
            for j, key in enumerate(labels)
            if controls[j * 2]["status"] == "mismatch"
            and controls[j * 2 + 1]["status"] == "observed"
        }
        if not qualified:
            raise ValueError("no usable checks")
        rows = []
        jobs = []
        for r in read(root / "paired-ledger.json"):
            if r["status"] == "unrun" or r["task"] not in qualified:
                continue
            folder = root / "trials" / r["key"]
            seen, stale = public_trace(folder / "trace.jsonl")
            if not seen:
                continue
            task = tasks[r["task"]]
            files = snapshot(folder / "submission")
            base = snapshot(Path(task["folder"]) / "workspace")
            if files.keys() != base.keys() or any(
                files[k] != base[k] for k in files if k not in task["editable"]
            ):
                raise ValueError("public submission mismatch")
            jobs.append((files, specs[r["task"]]))
            rows.append((r, stale))
        observations = list(pool.map(exercise, jobs))
    write(out / "observations.json", observations)
    excluded = read(control)["scores"]["downgraded"]["adapter"]
    counts = {k: Counter() for k in ("old", "new")}
    by_task = {k: Counter() for k in qualified}
    for (r, stale), obs in zip(rows, observations, strict=True):
        grade = "pass" if r["passed"] and r["key"] not in excluded else "miss"
        section = counts[r["arm"]]
        section[grade] += 1
        section[grade + "/" + obs["status"]] += 1
        if obs["status"] == "mismatch" and not stale:
            section[grade + "/no_later_edit"] += 1
        by_task[r["task"]][r["arm"] + "/" + grade + "/" + obs["status"]] += 1
    report = dict(
        live_search=False,
        production=False,
        scope="selected exposed public replays",
        eligible=sorted(qualified),
        observations=fingerprint(observations),
        counts=counts,
        by_task=by_task,
    )
    write(out / "summary.json", report)
    print(report)


if __name__ == "__main__":
    run(*map(Path, sys.argv[1:]))
