"""Score compatibility diagnostics on exposed public repairs after freezing the examples."""

from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from luna import contract_review
from promotion.common import digest, read, write, fingerprint
from public_compat import plan_for_task
from contract_review_audit import exercise, snapshot
from public_review_audit import public_trace
from rrsi import qualification


def audit(root, control, out, *, require_caller=True):
    if (
        digest(root / "paired.json") != qualification.INPUTS["protocol"]
        or digest(root / "paired-ledger.json") != qualification.INPUTS["ledger"]
    ):
        raise ValueError("wrong development archive")
    plan = read(root / "paired.json")
    tasks = plan["tasks"]
    out.mkdir()
    write(
        out / "protocol.json",
        dict(
            scope="retrospective source compatibility only",
            require_caller=require_caller,
            live_search=False,
            prediction="A public initializer that used to compile can be lost while the ordinary example still passes. Record disagreements on verified passes and hold automatic rejection. No claim about actual recovery.",
            module=digest(Path(__file__).with_name("public_compat.py")),
            checks=digest(Path(contract_review.__file__)),
            audit=digest(Path(__file__)),
            control=digest(control),
        ),
    )

    def prepare(t):
        return (
            plan_for_task(plan, t, require_caller=require_caller)
            if t["split"] == "evolve" and "public API" in t["prompt"]
            else (None, "unknown scope")
        )

    with ThreadPoolExecutor(max_workers=4) as pool:
        frozen = list(pool.map(prepare, tasks))
        options = {
            t["id"]: p["contract_review"] for t, (p, _) in zip(tasks, frozen, strict=True) if p
        }
        reasons = Counter(r for _, r in frozen)
        write(out / "examples.json", options)
        controls = []
        names = []
        for t in tasks:
            if t["id"] not in options:
                continue
            base = Path(t["folder"])
            reference = {**snapshot(base / "workspace"), **snapshot(base / "solution")}
            controls.append((reference, options[t["id"]]))
            names.append(t["id"])
        answers = list(pool.map(exercise, controls))
        write(out / "references.json", answers)
        ok = {k for k, x in zip(names, answers, strict=True) if x["status"] == "observed"}
        jobs = []
        rows = []
        for r in read(root / "paired-ledger.json"):
            if r["status"] == "unrun" or r["task"] not in ok:
                continue
            f = root / "trials" / r["key"]
            seen, stale = public_trace(f / "trace.jsonl")
            if not seen:
                continue
            rows.append((r, stale))
            jobs.append((snapshot(f / "submission"), options[r["task"]]))
        outcomes = list(pool.map(exercise, jobs))
    write(out / "outcomes.json", outcomes)
    exclusions = read(control)["scores"]["downgraded"]["adapter"]
    tally = {"old": Counter(), "new": Counter()}
    signals = []
    for (r, stale), o in zip(rows, outcomes, strict=True):
        grade = "pass" if r["passed"] and r["key"] not in exclusions else "miss"
        tally[r["arm"]][grade + "/" + o["status"]] += 1
        if o["status"] == "mismatch":
            signals.append(dict(key=r["key"], grade=grade, stale=stale, example=o["finding"]))
    summary = dict(
        production=False,
        live_search=False,
        source=fingerprint(outcomes),
        eligibility=reasons,
        reference_excluded=sorted(set(names) - ok),
        counts=tally,
        signals=signals,
    )
    write(out / "summary.json", summary)
    print(summary)


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser()
    for field in ("root", "control", "out"):
        parser.add_argument(field, type=Path)
    parser.add_argument("--all-aggregates", action="store_true")
    args = parser.parse_args()
    audit(args.root, args.control, args.out, require_caller=not args.all_aggregates)
