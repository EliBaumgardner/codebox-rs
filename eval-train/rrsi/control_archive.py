"""Replay exposed receipts only. The original grades and usage remain immutable."""

from collections import Counter
from pathlib import Path

from luna import completion
from promotion.common import digest, read
from . import luna_branches, qualification


def delivery(dest, row, image):
    # The archived CLI could grade a saved patch after stopping before an answer.
    if row["handoff"] != "budget_exhausted":
        return completion.assess(row["task"], row, dest, image)
    grade = row["status"]
    first = completion.markers(dest / "verifier.log")
    if (
        row["tokens"] < 200000
        or (dest / "output.jsonl").read_bytes()
        or not row["edits"]
        or grade not in ("pass", "fail")
        or first != completion.markers(dest / "regrade.log")
        or (grade == "pass") != all(first)
    ):
        raise ValueError("unresolved budget stop")
    issues = ["incomplete_handoff"]
    if grade == "fail":
        issues.append("failed_grade")
    return dict(
        issues=issues,
        handoff=row["handoff"],
        functional_grade=grade,
        verified_delivery=False,
    )


def verified(root, plan, rows):
    issues = Counter()
    records = []
    downgraded = {}
    for row in rows:
        result = delivery(root / "trials" / row["key"], row, plan["image"])
        scored = completion.scored(row, result)
        issues.update(scored["issues"])
        status = scored["status"]
        if status != row["status"]:
            downgraded[row["key"]] = result["issues"]
        records.append(
            dict(
                task=row["task"],
                arm=row["arm"],
                repeat=row["block"],
                status=status,
                passed=result["verified_delivery"],
                tokens=row["tokens"],
                over_reference=row["over_reference"],
                functional=row["status"],
                incomplete=row["status"] == "missing_edit"
                or row["handoff"] != "answered",
            )
        )
    return dict(rows=records, issues=dict(issues), downgraded=downgraded)


def audit(protocol, inventory):
    inputs = read(protocol)["inputs"]
    return audit_inputs(inputs, inventory)


def audit_inputs(inputs, inventory):
    _, identity = luna_branches.archived_inputs(inputs, inventory)
    paths = {k: Path(v) for k, v in inputs.items()}
    if {k: digest(v) for k, v in paths.items()} != qualification.INPUTS:
        raise ValueError("archive changed")
    plan = read(paths["protocol"])
    copies = read(inventory / "cli-plan.json")
    if copies["panel_hash"] != plan["panel_hash"] or {
        t["id"]: t["sha256"] for t in copies["tasks"]
    } != {t["id"]: t["sha256"] for t in plan["tasks"]}:
        raise ValueError("task mismatch")
    families = read(paths["history"])["scored"]["families"]
    prior = [
        r
        for r in read(inventory / "ledger.json")
        if r["arm"] in ("A", "A2") and r["task"] in families
    ]
    paired = [r for r in read(paths["ledger"]) if r["status"] != "unrun"]
    if len(prior) != 270 or len(paired) != 288:
        raise ValueError("incomplete audit")
    return dict(
        identity=identity,
        schedule={k: plan[k] for k in ("looks", "seed", "proposals")},
        copies=verified(inventory, copies, prior),
        adapter=verified(paths["ledger"].parent, plan, paired),
        tasks=[
            {k: t[k] for k in ("id", "family", "area", "protected")}
            for t in plan["tasks"]
        ],
        version=qualification.version(),
    )
