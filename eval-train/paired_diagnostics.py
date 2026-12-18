"""Attribute variance to delivery and grade changes with the paired ledger intact."""

from pathlib import Path
from collections import Counter, defaultdict
import argparse
from itertools import combinations
from statistics import mean, median
import json
from eval_suite import campaign
from paired_results import paired_summary


def derive(root, plan, rows):
    if len(rows) != len(set(r["key"] for r in rows)):
        raise ValueError("duplicate observations")
    groups = defaultdict(list)
    for r in rows:
        if r["status"] not in ("pass", "fail", "missing_edit"):
            raise ValueError("incomplete records")
        folder = root / "trials" / r["key"]
        records = list(map(json.loads, (folder / "trace.jsonl").read_text().splitlines()))
        tests = [
            o.get("content", "")
            for item in records
            for o in item.get("observations", [])
            if "example completed" in o.get("content", "")
            and "[exit code 0]" in o.get("content", "")
        ]
        usage = list(map(json.loads, (folder / "usage.jsonl").read_text().splitlines()))
        if (
            sum(c["provider_prompt_tokens"] + c["provider_completion_tokens"] for c in usage)
            != r["tokens"]
        ):
            raise ValueError("usage drift")
        first = campaign.read(folder / "cli-0.json")
        groups[r["arm"]].append(
            dict(
                r,
                repeated_visible_success=len(tests) > 1,
                hidden_failure=r["status"] == "fail"
                and "example completed" in (folder / "verifier.log").read_text(errors="replace"),
                initial_catalog="write" in first.get("catalog", []),
                cached=sum(c["cached_input"] for c in usage),
            )
        )
    out = paired_summary(plan, rows)
    for arm, trials in groups.items():
        stats = out[arm]
        pairs = Counter()
        for t in plan["tasks"]:
            same = [r for r in trials if r["task"] == t["id"]]
            pairs.update(
                "/".join(sorted((x["status"], y["status"]))) for x, y in combinations(same, 2)
            )
        stats.update(
            same_task_pairs=dict(pairs),
            cached=sum(r["cached"] for r in trials),
            duplicate_examples=sum(r["repeated_visible_success"] for r in trials),
            hidden_failures=sum(r["hidden_failure"] for r in trials),
            offered_writes=sum(r["initial_catalog"] for r in trials),
            average_seconds=mean(r["seconds"] for r in trials),
            median_calls=median(r["calls"] for r in trials),
            verified_and_answered=sum(r["passed"] and r["handoff"] == "answered" for r in trials),
            resubmission_status=dict(Counter(r["status"] for r in trials if r["clarifications"])),
            blocks=[sum(r["passed"] for r in trials if r["block"] == b) for b in range(len(trials) // len(plan["tasks"]))],
        )
    return out


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    args = p.parse_args()
    base = args.root
    plan = campaign.read(base / "paired.json")
    summary = campaign.read(base / "summary.json")
    ledger = campaign.read(base / "paired-ledger.json")
    if campaign.fingerprint(plan) != summary["digest"]:
        raise ValueError("plan changed")
    results = {}
    for k in summary["stages"]:
        rows = ledger[: 2 * int(k) * len(plan["tasks"])]
        if campaign.fingerprint(rows) != campaign.read(base / f"look-{k}.json")["records"]:
            raise ValueError("ledger not verified")
        results[k] = derive(base, plan, rows)
    campaign.lock(base / "diagnostics.json", results)
