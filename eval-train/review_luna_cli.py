"""Describe completed CLI attempts and matched slots without treating unrun work as failures."""

import argparse
from collections import Counter, defaultdict
from pathlib import Path
import json
from statistics import mean, median
from eval_suite import campaign
from luna import report


def inspect(root):
    plan = campaign.read(root / "cli-plan.json")
    if plan.get("transport") != "codex-cli":
        raise ValueError("expected the CLI study")
    ledger = report.ledger(plan, root)
    entries = defaultdict(dict)
    attempts = []
    for row in ledger:
        if row["status"] in ("unrun", "interrupted"):
            continue
        dest = root / "trials" / row["key"]
        if row["status"] not in report.GRADES:
            continue
        calls = [campaign.read(dest / f"cli-{i}.json") for i in range(row["calls"])]
        trace = dest / "trace.jsonl"
        events = [json.loads(s) for s in trace.read_text().splitlines()] if trace.exists() else []
        tool_counts = Counter(t["name"] for e in events for t in e.get("tool_calls", []))
        mode = events[0]["extra"]["turn_policy"]["profile"]["mode"] if events else "plain"
        attempts.append(
            dict(
                row,
                mode=mode,
                actions=tool_counts,
                cached=sum(
                    json.loads(s)["cached_input"]
                    for s in (dest / "usage.jsonl").read_text().splitlines()
                ),
                malformed=sum(1 for c in calls if c.get("malformed_action")),
                public_pass=bool(
                    (dest / "verifier.log").is_file()
                    and "example completed"
                    in (dest / "verifier.log").read_text(errors="replace").splitlines()
                ),
            )
        )
        entries[(row["block"], row["task"])][row["arm"]] = row
    groups = {}
    for label, arms in (
        ("plain", ("B",)),
        ("unchanged", ("A", "A2")),
        ("A", ("A",)),
        ("A2", ("A2",)),
    ):
        data = [r for r in attempts if r["arm"] in arms]
        if not data:
            continue
        groups[label] = dict(
            report.counts(data),
            cached=sum(r["cached"] for r in data),
            calls=sum(r["calls"] for r in data),
            median_seconds=median(r["seconds"] for r in data),
            mean_seconds=mean(r["seconds"] for r in data),
            malformed_calls=sum(r["malformed"] for r in data),
            over_reference=sum(r["over_reference"] for r in data),
            hidden_failures=sum(r["status"] == "fail" and r["public_pass"] for r in data),
        )
    pairs = [x for x in entries.values() if {"A", "A2"} <= x.keys()]
    paired = Counter("|".join(x[arm]["status"] for arm in ("A", "A2")) for x in pairs)
    triples = [x for x in pairs if "B" in x]
    return dict(
        complete=campaign.read(root / "baseline.json")["complete"],
        plan=campaign.fingerprint(plan),
        scheduled=len(ledger),
        statuses=Counter(r["status"] for r in ledger),
        groups=groups,
        matched_pairs=len(pairs),
        matched_triples=len(triples),
        paired=paired,
        discrepancies=sum(x["A"]["passed"] != x["A2"]["passed"] for x in pairs),
        matched_passes={a: sum(x[a]["passed"] for x in triples) for a in ("A", "A2", "B")},
        routing=Counter(f"{r['mode']} {r['status']}" for r in attempts),
        attempts=attempts,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("study", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    campaign.lock(args.out, inspect(args.study))
