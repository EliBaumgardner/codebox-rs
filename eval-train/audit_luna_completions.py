"""Reconcile existing operator summaries across three development studies without inference."""

from collections import Counter
from pathlib import Path
import sys

from eval_suite import workers
from luna import completion, production, report
from promotion.common import digest, fingerprint, read, write

ARCHIVES = {
    "gate-notice": "18e545e11350ed6465ba2683cef95ec7c0d914dc5fd561526afa3c5cf68beda1",
    "luna-prefix": "714eac8f54a5e84880a7f71a3bd320a60008d251af7e49a3aacc6c69cfcf90da",
    "lean-review": "5cb6aeeacfcc16927f2353d8eefda257ad33385adf03b5c3b7f6ba0e83abcfca",
}


def schedule(name, source, runs):
    if name == "gate-notice":
        root = runs / "luna-checkpoint.6GskjDtC/pairs"
        for task in ["frame_clock", *source["paired"]]:
            for arm in ("current", "notice"):
                yield (
                    task,
                    arm,
                    task == "frame_clock",
                    root / (task + "-" + arm),
                    source["records"][task][arm],
                )
    else:
        if name == "luna-prefix":
            design = source["designs"]["clean-design.json"]
            prefix, arms, receipts = "clean", ("control", "review"), source["receipts"]
        else:
            design = source["design"]
            prefix, arms, receipts = "extra", ("review", "lean"), source["live"]
        for task in [design["probe"], *design["tasks"]]:
            for arm in arms:
                key = f"{prefix}-{task}-{arm}"
                yield (
                    task,
                    arm,
                    task == design["probe"],
                    runs / Path(design["run"]).name / key,
                    receipts["rows"][key],
                )


def inspect(task, out, record):
    plan = read(out / "plan.json")
    summary = read(out / "summary.json")
    (slot,) = plan["schedule"]
    (spec,) = plan["tasks"]
    if (
        fingerprint(plan) != record["plan"]
        or spec["id"] != task
        or spec["split"] != "evolve"
        or slot["key"] != task + ".0.A"
        or plan["release"] != summary["release"]
        or plan["delivery"] != "state-aware"
        or summary["search"]
        or any(
            summary[k] != record[k]
            for k in (
                "release",
                "evidence",
                "grade",
                "tokens",
                "calls",
                "handoff",
                "edits",
                "plan",
            )
        )
    ):
        raise ValueError("changed signed development record")
    dest = out / "trials" / slot["key"]
    row = read(dest / "result.json")
    if (
        report.evidence_hash(dest) != record["evidence"]
        or read(dest / "receipt.json") != record["evidence"]
        or row["status"] != summary["grade"]
        or any(row[k] != summary[k] for k in ("tokens", "calls", "handoff", "edits"))
        or row["tokens"] != row["observed_tokens"]
        or not 0 < row["tokens"] <= plan["token_cap"]
    ):
        raise ValueError("changed trial or charge")
    result = completion.assess(task, row, dest, plan["image"])
    return dict(
        result,
        submission=fingerprint(workers.files(dest / "submission")),
        tokens=row["tokens"],
        calls=row["calls"],
        evidence=record["evidence"],
    )


def audit(runs):
    results = {}
    for name, expected in ARCHIVES.items():
        path = Path("results") / f"2026-12-17-{name}.json"
        if digest(path) != expected:
            raise ValueError("published archive drift")
        rows = {}
        counts = {}
        release = None
        for task, arm, probe, out, record in schedule(name, read(path), runs):
            if release is None:
                release = record["release"]
                production.production_binary(release, Path.home() / "promotions")
            if record["release"] != release or arm in rows.get(task, {}):
                raise ValueError("release drift or duplicate arm")
            r = inspect(task, out, record)
            rows.setdefault(task, {})[arm] = dict(r, probe=probe)
            if not probe:
                counts.setdefault(arm, Counter()).update(
                    attempts=1,
                    tokens=r["tokens"],
                    calls=r["calls"],
                    functional_pass=int(r["functional_grade"] == "pass"),
                    verified=int(r["verified_delivery"]),
                    review=int(r["review_answer"]),
                    public_but_failed=int(
                        r["public_example"] and r["functional_grade"] == "fail"
                    ),
                    incomplete=int(r["handoff"] != "answered"),
                )
        shared = [
            t
            for t, pair in rows.items()
            if all(r["review_answer"] and not r["probe"] for r in pair.values())
        ]
        results[name] = dict(
            counts=counts, shared_review=shared, rows=rows, release=release
        )
    return dict(
        archives=ARCHIVES,
        studies=results,
        script=digest(Path(__file__)),
        checker=digest(Path(completion.__file__)),
    )


if __name__ == "__main__":
    result = audit(Path.home() / "runs")
    write(Path(sys.argv[1]), result)
    print(fingerprint(result))
    for name, x in result["studies"].items():
        print(name, x["counts"], x["shared_review"])
