"""Descriptive accounting for audited paired repairs. No simulation or dispatch."""

import argparse
from collections import Counter, defaultdict
import json
from pathlib import Path
from paired_diagnostics import derive
from promotion.common import digest, read, write
from rrsi.validation_receipts import load


def summarize(root, plan, rows, prior, excluded):
    baseline = derive(root, plan, rows)
    tasks = {t["id"]: t for t in plan["tasks"]}
    if len({x["family"] for x in tasks.values()}) != len(tasks):
        raise ValueError("require one representative per family")
    groups = defaultdict(Counter)
    for r in prior:
        if r["task"] not in excluded and r["arm"] in ("A", "A2"):
            groups[r["task"]][r["status"]] += 1
    if set(groups) != set(tasks) - set(excluded) or any(
        sum(v.values()) != 6 for v in groups.values()
    ):
        raise ValueError("incomplete history")
    by_slot = {(r["task"], r["block"], r["arm"]): r for r in rows}
    pairs = [
        (x, by_slot[t, i, "new"]) for (t, i, a), x in by_slot.items() if a == "old"
    ]
    if len(pairs) * 2 != len(rows):
        raise ValueError("incomplete pairs")
    changes = defaultdict(Counter)
    by_area = defaultdict(Counter)
    exposure = defaultdict(Counter)
    phases = defaultdict(Counter)
    observations = Counter()
    for old, new in pairs:
        task = new["task"]
        gain = int(new["passed"]) - int(old["passed"])
        cost = new["tokens"] - old["tokens"]
        by_area[tasks[task]["area"]].update(
            n=1,
            old=old["passed"],
            new=new["passed"],
            gains=gain > 0,
            losses=gain < 0,
            token_delta=cost,
        )
        for label in (old["status"] + "/" + new["status"], "total"):
            changes[label].update(
                n=1, token_delta=cost, call_delta=new["calls"] - old["calls"]
            )
        if task in groups:
            history = groups[task]
            key = "missing" if history["missing_edit"] else "no_missing"
            labels = [key] + (["perfect"] if history["pass"] == 6 else [])
            for label in labels:
                exposure[label].update(
                    n=1,
                    old=old["passed"],
                    new=new["passed"],
                    later_old_missing=old["status"] == "missing_edit",
                    token_delta=cost,
                )
        for r in (old, new):
            path = root / "trials" / r["key"]
            calls = [
                json.loads(v) for v in (path / "usage.jsonl").read_text().splitlines()
            ]
            if len(calls) != r["calls"]:
                raise ValueError("missing CLI usage")
            for i, c in enumerate(calls):
                response = read(path / f"cli-{i}.json")
                messages = [
                    x["item"]["text"]
                    for x in response["events"]
                    if x.get("type") == "item.completed"
                    and x.get("item", {}).get("type") == "agent_message"
                ]
                if not messages:
                    raise ValueError("no decoded agent message")
                ops = json.loads(messages[-1])["operations"]
                if not isinstance(ops, list):
                    raise ValueError("invalid operations")
                correction = response.get("repair_state", {}).get("correction")
                if not i:
                    phase = "initial"
                elif correction:
                    phase = "clarification"
                elif i == len(calls) - 1 and not ops:
                    phase = "last_without_operations"
                else:
                    phase = "other"
                phases[r["arm"] + "/" + phase].update(
                    calls=1,
                    tokens=c["provider_prompt_tokens"]
                    + c["provider_completion_tokens"],
                    cached=c["cached_input"],
                )
        path = root / "trials" / new["key"]
        public = "example completed" in (path / "verifier.log").read_text().splitlines()
        trace = [json.loads(v) for v in (path / "trace.jsonl").read_text().splitlines()]
        visible = any(
            "example completed" in o["content"].splitlines()
            and "[exit code 0]" in o["content"]
            for turn in trace
            for o in turn.get("observations", [])
        )
        observations.update(
            wrong_after_example=public and not new["passed"],
            wrong_without_example=not public and not new["passed"],
            wrong_after_visible_success=visible and not new["passed"],
            clarification_attempts=bool(new["clarifications"]),
            failures_on_clarified_attempts=bool(new["clarifications"])
            and not new["passed"],
            above_reference=new["over_reference"],
        )
    return dict(
        pairs=len(pairs),
        areas=dict(by_area),
        by_outcome=dict(changes),
        earlier_family_history=dict(exposure),
        new=observations,
        charges=dict(phases),
        transitions=baseline["transitions"],
        unscored=True,
    )


def audited(protocol, inventory):
    _, identity = load(protocol, inventory)
    cfg = read(protocol)["inputs"]
    path = Path(cfg["ledger"])
    paired = read(Path(cfg["protocol"]))
    older = read(inventory / "cli-plan.json")
    if older["panel_hash"] != paired["panel_hash"] or {
        t["id"]: t["sha256"] for t in older["tasks"]
    } != {t["id"]: t["sha256"] for t in paired["tasks"]}:
        raise ValueError("fixture drift")
    rows = [x for x in read(path) if x["status"] != "unrun"]
    return dict(
        sources=dict(
            identity["inputs"],
            previous=digest(inventory / "ledger.json"),
            script=digest(Path(__file__)),
        ),
        **summarize(
            path.parent,
            paired,
            rows,
            read(inventory / "ledger.json"),
            identity["excluded"],
        ),
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for arg in ("protocol", "inventory", "out"):
        parser.add_argument(arg, type=Path)
    a = parser.parse_args()
    write(a.out, audited(a.protocol, a.inventory))
