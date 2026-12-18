"""Reconcile isolated first-edit trials with the receipts and summarize by arm."""

from collections import Counter
from pathlib import Path
from statistics import median
import argparse
import math

from efficiency import run, audit
from eval_suite import campaign as c, workers
from luna import report
from local_delivery import measurement, check_probes


def verified(source, out):
    manifest = c.read(out / "manifest.json")
    result = c.read(out / "status.json")
    if result["manifest"] != c.fingerprint(manifest):
        raise ValueError("manifest drift")
    tasks = {x["id"]: x for x in c.read(source / "plan.json")["tasks"]}
    tasks["probe"] = manifest["probe"]
    slots = manifest["probes"] + manifest["schedule"]
    rows = result["rows"]
    if result["state"] != "complete" or result["unrun"] or len(slots) != len(rows):
        raise ValueError("incomplete run")
    seen = set()
    for slot, row in zip(slots, rows, strict=True):
        task = tasks[slot["task"]]
        if task["sha256"] != c.fingerprint(workers.files(Path(task["folder"]))):
            raise ValueError("task changed")
        dest = out / slot["key"]
        replay = run.replay(dest, "local", slot, task, seen)
        if replay["status"] not in audit.GRADES:
            raise ValueError("invalid assignment")
        if manifest.get("verified_local") and slot["task"] != "probe":
            if replay.get("delivery", {}).get("functional_grade") != replay["status"]:
                raise ValueError("missing or inconsistent delivery evidence")
        metrics = measurement(dest, replay, manifest["mode"])
        if "public_checks" not in row["metrics"] and not metrics["public_checks"]:
            metrics.pop("public_checks")
        replay["metrics"] = metrics
        if replay != row:
            raise ValueError("measurement drift")
    if reason := check_probes(rows[:2]):
        raise ValueError(reason)
    return rows[2:]


def distribution(values):
    values = sorted(v for v in values if v is not None)
    if not values:
        return None
    return dict(
        n=len(values),
        median=round(median(values), 3),
        p95=values[math.ceil(0.95 * len(values)) - 1],
        maximum=values[-1],
    )


def summarize(rows):
    data = {}
    for arm in sorted({r["arm"] for r in rows}):
        group = [r for r in rows if r["arm"] == arm]
        counts = Counter(r["status"] for r in group)
        metrics = [r["metrics"] for r in group]
        tokens = sum(r["tokens"] for r in group)
        data[arm] = dict(
            n=len(group),
            passes=counts["pass"],
            wrong=counts["fail"],
            missing=counts["missing_edit"],
            answered_passes=sum(
                r["passed"] and r["handoff"] == "answered" for r in group
            ),
            tokens=tokens,
            tokens_per_pass=round(tokens / counts["pass"]) if counts["pass"] else None,
            latency=distribution(r["seconds"] for r in group),
            restarts=sum(m["restarts"] for m in metrics),
            repeated_reads=sum(m["repeated_reads"] for m in metrics),
            rejected_writes=sum(
                a["error"] and a["name"] in {"edit_file", "write_file", "edit", "write"}
                for m in metrics
                for s in m["steps"]
                for a in s["actions"]
            ),
            changed_calls=sum(m["changed_calls"] for m in metrics),
            first_diff=distribution(m["first_diff"] for m in metrics),
            last_check_gap=distribution(m["last_check_gap"] for m in metrics),
            final_answer=distribution(
                m["last_answer"] for m in metrics if m["steps"][-1]["finish"] == "stop"
            ),
            families={
                t: [r["status"] for r in group if r["task"] == t]
                for t in sorted({r["task"] for r in group})
            },
        )
        if any("delivery" in r for r in group):
            data[arm].update(
                verified_deliveries=sum(r["delivery"]["verified_delivery"] for r in group),
                review_answers=[r["key"] for r in group if r["delivery"]["review_answer"]],
                test_timeouts=[r["key"] for r in group if r.get("test_timeout")],
                cutoff_recoveries=sum(bool(m.get("cutoff_recovery")) for m in metrics),
                canvas_checks={r["key"]: r["delivery"]["canvas_check"]
                               for r in group if "canvas_check" in r["delivery"]},
                loader_checks={r["key"]: r["delivery"]["loader_check"]
                               for r in group if r["delivery"]["loader_check"]},
            )
    return data


def assess(candidate, control):
    losses = [
        name
        for name, grades in control["families"].items()
        if candidate["families"][name].count("pass") < grades.count("pass")
    ]
    tests = dict(
        fewer_missing=candidate["missing"] < control["missing"],
        more_passes=candidate["passes"] > control["passes"],
        retain_families=not losses,
        wrong=candidate["wrong"] <= control["wrong"],
        answers=candidate["answered_passes"] >= control["answered_passes"],
        cost=candidate["tokens"] <= control["tokens"],
        latency=candidate["latency"]["p95"] <= control["latency"]["p95"],
    )
    if "verified_deliveries" in candidate:
        tests["verified_deliveries"] = candidate["verified_deliveries"] >= control["verified_deliveries"]
    return dict(lost_families=losses, unmet=[k for k, v in tests.items() if not v])


def describe(rows):
    stats = summarize(rows)
    checks = {
        arm: {
            control: assess(stats[arm], stats[control])
            for control in ["control", "copy"]
            if control in stats
        }
        for arm in stats
        if arm not in ("control", "copy")
    }
    result = dict(arms=stats, comparisons=checks, scope="selected diagnostics only")
    if rows and all("delivery" in r for r in rows):
        result["matched"] = matched_results(rows)
    return result


def matched_results(rows):
    """Compare the same task and repeat. Tied totals can hide swapped losses."""
    arms = sorted({r["arm"] for r in rows})
    by_key = {(r["block"], r["task"], r["arm"]): r for r in rows}
    keys = sorted({(b, t) for b, t, _ in by_key})
    if len(by_key) != len(rows) or len(rows) != len(keys) * len(arms):
        raise ValueError("unbalanced local comparison")
    result = {}
    for a in arms:
        for b in arms:
            if a == b or b not in ("control", "copy") or a == "copy":
                continue
            pairs = [(by_key[i, t, a], by_key[i, t, b]) for i, t in keys]
            result[f"{a}_vs_{b}"] = dict(
                functional_losses=[x["key"] for x, y in pairs if y["passed"] and not x["passed"]],
                functional_wins=[x["key"] for x, y in pairs if x["passed"] and not y["passed"]],
                verified_losses=[x["key"] for x, y in pairs
                                 if y["delivery"]["verified_delivery"]
                                 and not x["delivery"]["verified_delivery"]],
            )
    return result


def baseline_summary(path):
    meta = c.read(path / "manifest.json")
    progress = c.read(path / "progress.json")
    if (
        progress["manifest"] != c.fingerprint(meta)
        or progress["state"] != "complete"
        or len(progress["rows"]) != len(meta["schedule"])
    ):
        raise ValueError("unfinished baseline")
    gaps, answers, combined, missing, first = [], [], [], [], []
    rows = progress["rows"]
    for slot, row in zip(meta["schedule"], rows, strict=True):
        dest = path / slot["key"]
        if (
            c.read(dest / "receipt.json") != report.evidence_hash(dest)
            or c.read(dest / "result.json") != row
        ):
            raise ValueError("baseline receipt drift")
        if row["task"] == "probe":
            continue
        a = [e for e in audit.lines(dest / "trace.jsonl") if e["source"] == "agent"]
        u = audit.lines(dest / "usage.jsonl")
        if len(a) != len(u) or row["tokens"] != row["trace_tokens"]:
            raise ValueError("baseline usage drift")
        last = [
            u[i + 1]["timestamp"] - u[i]["timestamp"] - u[i + 1]["latency_ms"] / 1000
            for i, e in enumerate(a[:-1])
            if any(t["name"] == "run_shell" for t in e.get("tool_calls", []))
        ]
        if last:
            gaps.append(round(last[-1], 3))
        if row["handoff"] == "answered" and not a[-1].get("tool_calls"):
            answers.append(u[-1]["latency_ms"] / 1000)
            if last:
                combined.append(round(last[-1] + answers[-1], 3))
        if row["status"] == "missing_edit":
            missing.append(row)
            capped = next(
                (
                    w
                    for w in u
                    if w["provider_completion_tokens"] == w["reserved_output_tokens"]
                ),
                None,
            )
            if capped:
                first.append(
                    capped["provider_prompt_tokens"]
                    + capped["provider_completion_tokens"]
                )
    return dict(
        scored=len(rows) - 1,
        counts=progress["counts"],
        tokens=progress["observed"],
        missing_with_first_cap=len(first),
        combined_tokens=distribution(first),
        no_write=sum(r["first_edit_step"] is None for r in missing),
        answered_passes=sum(
            r["passed"] and r["handoff"] == "answered" for r in rows[1:]
        ),
        last_shell_gap=distribution(gaps),
        final_answer=distribution(answers),
        combined_seconds=distribution(combined),
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("out", type=Path)
    p.add_argument("--source", type=Path)
    p.add_argument("--save", type=Path, required=True)
    args = p.parse_args()
    result = (
        describe(verified(args.source, args.out))
        if args.source
        else baseline_summary(args.out)
    )
    c.write(args.save, result)
