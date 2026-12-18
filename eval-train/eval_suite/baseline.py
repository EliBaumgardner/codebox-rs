"""Measure the incumbent without consuming validation or nominating a winner."""

import fcntl
from collections import Counter

from . import calibration, campaign
from .comparison import edit_counts, edit_status


def summarize(plan, rows, invalid):
    invalid = set(invalid)
    details = {}
    for task in plan["tasks"]:
        name = task["id"]
        attempts = [r for r in rows if r["task"] == name]
        if sorted(r["repeat"] for r in attempts) != list(range(plan["repeats"])):
            raise ValueError(f"incomplete or duplicate trials for {name}")
        verified = []
        for row in attempts:
            if row["arm"] != "baseline" or row["passed"] != (row["status"] == "pass"):
                raise ValueError("inconsistent incumbent record")
            key = campaign._key("baseline", name, row["repeat"])
            if key not in invalid and row["passed"]:
                verified.append(row["repeat"])
        details[name] = dict(
            split=task["split"],
            family=task["family"],
            verified_repeats=sorted(verified),
            statuses=dict(Counter(edit_status(r) for r in attempts)),
            **edit_counts(attempts, invalid),
            observed_tokens=sum(r.get("observed_tokens", r["tokens"]) or 0 for r in attempts),
            unknown_usage=sum(r["tokens"] is None for r in attempts),
        )
    n = len(rows)
    solved = sum(len(t["verified_repeats"]) for t in details.values())
    observed = sum(t["observed_tokens"] for t in details.values())
    complete = not invalid and all(
        type(r["tokens"]) is int
        and r["tokens"] > 0
        and (plan["token_cap"] is None or r["tokens"] <= plan["token_cap"])
        and r["status"] in {"pass", "fail", "missing_edit"}
        for r in rows
    )
    return dict(
        run=campaign.fingerprint(plan),
        complete=complete,
        attempts=n,
        **edit_counts(rows, invalid),
        verified_passes=solved,
        verified_fraction=solved / n,
        observed_tokens=observed,
        tokens_per_success=observed / solved if complete and solved else None,
        all_repeats_passed=sorted(
            name for name, t in details.items() if len(t["verified_repeats"]) == plan["repeats"]
        ),
        invalid=sorted(invalid),
        tasks=details,
    )


def measure(path, out):
    plan = campaign.plan_from(path, baseline_only=True)
    out.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (out / "controller.lock").open("a") as guard:
        fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
        rows = campaign._run(plan, out)
        if plan != campaign.plan_from(path, baseline_only=True):
            raise ValueError("baseline inputs changed")
        corpus, invalid = calibration.audit(plan, out)
        result = summarize(plan, rows, invalid)
        campaign.write(out / "positives.json", corpus)
        campaign.write(out / "baseline.json", result)
        return result
