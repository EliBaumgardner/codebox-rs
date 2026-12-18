"""Paired comparisons. An observed loss is always visible, even when evidence is weak."""

from collections import defaultdict
from math import log, sqrt
from statistics import mean


def _bounds(delta, n, radius, alpha):
    # Hoeffding bound on independent bounded differences in [-radius, radius].
    half = radius * sqrt(2 * log(2 / alpha) / n)
    return [max(-radius, delta - half), min(radius, delta + half)]


def edit_status(row):
    """Read legacy no-change records without rewriting frozen evidence."""
    if row["status"] == "fail" and row.get("edits") == []:
        return "missing_edit"
    return row["status"]


def edit_counts(rows, invalid=()):
    """Conditional correctness excludes non-delivery. Keep all assignments visible."""
    counts = dict(passed_edits=0, failed_edits=0, missing_edits=0, invalid_attempts=0)
    keys = {"pass": "passed_edits", "fail": "failed_edits", "missing_edit": "missing_edits"}
    for row in rows:
        key = f"{row['task']}.{row['repeat']}.{row['arm']}"
        status = "invalid" if key in invalid else edit_status(row)
        counts[keys.get(status, "invalid_attempts")] += 1
    submitted = counts["passed_edits"] + counts["failed_edits"]
    total = sum(counts.values())
    return dict(
        **counts,
        submitted_edits=submitted,
        submitted_accuracy=counts["passed_edits"] / submitted if submitted else None,
        submission_rate=submitted / total if total else None,
        success_per_attempt=counts["passed_edits"] / total if total else None,
    )


def _metrics(rows):
    passed = sum(r["passed"] for r in rows)
    known = all(r["tokens"] is not None for r in rows)
    total = sum(r["tokens"] for r in rows) if known else None
    return {
        **edit_counts(rows),
        "solved": passed,
        "attempts": len(rows),
        "pass_at_1": passed / len(rows),
        "all_pass": int(passed == len(rows)),
        "tokens": total,
        "tokens_per_success": total / passed if known and passed else None,
        "timeouts": sum(r["status"] == "timeout" for r in rows),
    }


def compare(tasks, rows, *, baseline, candidate, repeats, token_cap, alpha, objective):
    """Score exactly one balanced panel, keeping correlated tasks together by family."""
    local = objective == "local_accuracy"
    if not tasks or repeats < 1 or baseline == candidate or not 0 < alpha < 1:
        raise ValueError("invalid comparison design")
    if not local and (type(token_cap) is not int or token_cap < 1):
        raise ValueError("invalid comparison design")
    if objective not in ("quality", "tokens", "local_accuracy"):
        raise ValueError("unknown objective")
    expected = {
        (a, t["id"], i) for a in (baseline, candidate) for t in tasks for i in range(repeats)
    }
    if len(expected) != 2 * len(tasks) * repeats:
        raise ValueError("duplicate task")
    groups = defaultdict(list)
    problems = []
    for row in rows:
        key = row["arm"], row["task"], row["repeat"]
        if key not in expected:
            raise ValueError(f"duplicate or unexpected trial {key}")
        expected.remove(key)
        if row["status"] not in {"pass", "fail", "missing_edit", "timeout", "limit", "violation"}:
            problems.append(f"{key} invalid trial")
            continue
        if type(row["passed"]) is not bool or row["passed"] != (row["status"] == "pass"):
            raise ValueError(f"inconsistent verdict {key}")
        if type(row["tokens"]) is not int or row["tokens"] <= 0:
            problems.append(f"{key} missing usage")
        elif local and row["status"] not in {"pass", "fail", "missing_edit"}:
            problems.append(f"{key} invalid local outcome")
        elif not local and row["tokens"] > token_cap:
            problems.append(f"{key} exceeded token cap")
        groups[key[:2]].append(row)
    if expected:
        problems.append(f"{len(expected)} missing trials")
    if problems:
        return {"decision": "inconclusive", "eligible": False, "problems": problems}

    by_family = defaultdict(list)
    details = {}
    # Simultaneous bounds for the two aggregate endpoints and all protected tasks.
    level = alpha / (2 + sum(t["protected"] for t in tasks))
    losses, gains, uncertain, regressions = [], [], [], []
    for task in tasks:
        name = task["id"]
        before, after = [_metrics(groups[arm, name]) for arm in (baseline, candidate)]
        delta = after["pass_at_1"] - before["pass_at_1"]
        bounds = _bounds(delta, repeats, 1, level)
        if delta < 0:
            losses.append(name)
        if delta > 0:
            gains.append(name)
        if task["protected"] and bounds[0] < 0:
            uncertain.append(name)
        if task["protected"] and bounds[1] < 0:
            regressions.append(name)
        if any(r["status"] == "violation" for r in groups[candidate, name]):
            regressions.append(name)
        details[name] = {
            "baseline": before,
            "candidate": after,
            "delta": delta,
            "bounds": bounds,
            "protected": task["protected"],
        }
        by_family[task["family"]].append(details[name])

    def summarize(arm):
        def average(field):
            return mean(mean(t[arm][field] for t in family) for family in by_family.values())

        quality = average("pass_at_1")
        cost = average("tokens") / repeats
        return {
            **edit_counts([row for row in rows if row["arm"] == (baseline if arm == "baseline" else candidate)]),
            "pass_at_1": quality,
            "pass_pow_k": average("all_pass"),
            "tokens_per_attempt": cost,
            "total_tokens": sum(t[arm]["tokens"] for t in details.values()),
            "tokens_per_success": cost / quality if quality else None,
        }

    old, new = summarize("baseline"), summarize("candidate")
    gain = new["pass_at_1"] - old["pass_at_1"]
    cost = new["tokens_per_attempt"] - old["tokens_per_attempt"]
    q = _bounds(gain, len(by_family), 1, level)
    c = None
    if not local:
        c = _bounds(cost, len(by_family), token_cap, level)
    raw_delta = new["total_tokens"] - old["total_tokens"]
    eligible = (
        not regressions
        and not losses
        and (local or (raw_delta <= 0 and cost <= 0))
        and gain >= 0
        and new["pass_at_1"] > 0
        and ((objective != "tokens" and gain > 0) or (objective == "tokens" and cost < 0))
    )
    decision = "inconclusive"
    if regressions or q[1] < 0 or (c is not None and c[0] > 0):
        decision = "regressed"
    elif eligible and not uncertain and q[0] >= 0 and (c is None or c[1] <= 0):
        if (objective != "tokens" and q[0] > 0) or (objective == "tokens" and c[1] < 0):
            decision = "improved"
    return {
        "decision": decision,
        "eligible": eligible,
        "baseline": old,
        "candidate": new,
        "families": len(by_family),
        "delta": gain,
        "quality_bounds": q,
        "tokens_delta": cost,
        "total_tokens_delta": raw_delta,
        "token_bounds": c,
        "gains": gains,
        "losses": losses,
        "protected_uncertain": uncertain,
        "regressions": sorted(set(regressions)),
        "tasks": details,
        "k": repeats,
        "alpha": alpha,
    }
