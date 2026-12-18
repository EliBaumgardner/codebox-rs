"""Reconcile paired results and cost without changing a frozen look."""

import argparse
from pathlib import Path
from collections import Counter, defaultdict
from statistics import mean, median
from math import comb, sqrt
import json
from eval_suite import campaign
from luna import report
from paired import run


def breakdown(groups):
    if not groups:
        raise ValueError("empty rows")
    k = len(groups[0])
    if k < 2 or any(len(g) != k for g in groups):
        raise ValueError("unequal repetitions")
    n = len(groups)
    total = [r for g in groups for r in g]
    q = mean(report.discordance([int(r["passed"]) for r in g]) for g in groups)

    def ordered(rows):
        return [[r["status"], r["handoff"]] for r in sorted(rows, key=lambda r: r["block"])]

    conditional = report.counts(total)
    conditional.update(
        calls=sum(r["calls"] for r in total),
        median_time=median(r["seconds"] for r in total),
        failed_user_outcome=sum(r["handoff"] != "answered" for r in total),
        verified_and_answered=sum(r["passed"] and r["handoff"] == "answered" for r in total),
        disagreement=q,
        panel_sd=sqrt(q / (2 * n)),
        triple_difference_sd=sqrt(q / (3 * n)),
        repeated_errors=sum(sum(r["status"] == "fail" for r in g) >= 2 for g in groups),
        all_pass=sum(all(r["passed"] for r in g) for g in groups),
        all_three=mean(comb(sum(r["passed"] for r in g), 3) / comb(k, 3) for g in groups)
        if k >= 3
        else None,
        grades_by_task={g[0]["task"]: ordered(g) for g in groups},
        corrections=sum(r["clarifications"] for r in total),
        corrected_passes=sum(r["clarifications"] and r["passed"] for r in total),
        over_reference=sum(r["over_reference"] for r in total),
    )
    return conditional


def paired_summary(plan, history):
    index = defaultdict(dict)
    for r in history:
        slot = (r["task"], r["block"])
        if r["arm"] in index[slot] or r["status"] not in report.GRADES:
            raise ValueError("invalid slot")
        index[slot][r["arm"]] = r
    if any(set(s) != {"old", "new"} for s in index.values()):
        raise ValueError("unmatched")
    result = {}
    names = [t["id"] for t in plan["tasks"]]
    for arm in ("old", "new"):
        result[arm] = breakdown(
            [[r for r in history if r["task"] == t and r["arm"] == arm] for t in names]
        )
    result["transitions"] = Counter(
        g["old"]["status"] + "/" + g["new"]["status"] for g in index.values()
    )
    result["area"] = {}
    for area in sorted({t["area"] for t in plan["tasks"]}):
        ids = {t["id"] for t in plan["tasks"] if t["area"] == area}
        result["area"][area] = {
            arm: report.counts([r for r in history if r["arm"] == arm and r["task"] in ids])
            for arm in ("old", "new")
        }
    return result


def audit(root):
    plan = campaign.read(root / "paired.json")
    run.audit(plan, root)
    state = campaign.read(root / "execution.json")
    rows = campaign.read(root / "paired-ledger.json")
    if state["completed_slots"] == 0:
        raise ValueError("no completed look")
    stages = {}
    for k, alpha in plan["looks"]:
        end = 2 * k * len(plan["tasks"])
        if end > state["completed_slots"]:
            break
        stage = paired_summary(plan, rows[:end])
        stage["decision"] = campaign.read(root / f"look-{k}.json")["decision"]
        stages[str(k)] = stage
    result = dict(
        digest=campaign.fingerprint(plan),
        stages=stages,
        execution=state,
        unrun=sum(r["status"] == "unrun" for r in rows),
    )
    campaign.lock(root / "summary.json", result)
    return result


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    args = parser.parse_args()
    print(json.dumps(audit(args.root)["execution"]))
