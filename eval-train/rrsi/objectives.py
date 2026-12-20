"""Evaluator-owned objective contracts. Shadow observations never authorize dispatch."""

from collections import Counter
from hashlib import sha256
import json
import math
from pathlib import Path
import re
import tomllib

from luna import completion

REGISTRY = {
    "logging": ("attempt_event", "exact_lifecycle"),
    "recovery": ("first_failure_per_family", "same_check_resolved"),
    "guard": ("action", "enforcement_before_effect"),
    "tool": ("operation", "authorized_transition"),
    "context": ("session_family", "current_fact_used"),
    "efficiency": ("assigned_family", "resource_saved"),
    "delivery": ("family", "verified_first_delivery"),
}
# Reviewed source windows only. Novel/mixed surfaces need separate review.
WINDOWS = {
    "crates/codebox-rig-adapter/src/kernel_guardrails.rs": "guard",
    "crates/codebox-rig-adapter/src/compaction.rs": "context",
    "crates/codebox-rig-adapter/src/kernel_cache.rs": "efficiency",
    "crates/codebox-rig-adapter/src/kernel_recovery.rs": "recovery",
    "crates/codebox-rig-adapter/src/kernel_run.rs": "delivery",
    "crates/codebox-rig-adapter/src/kernel_tools.rs": "tool",
    "crates/codebox-rig-adapter/src/lib.rs": "logging",
}
BINDINGS = (
    "operator",
    "controller",
    "source",
    "executable",
    "policy",
    "worker",
    "provider",
    "actor",
    "model",
    "capabilities",
    "parser",
    "observer",
    "scorer",
    "index",
    "splits",
    "schedule",
    "limits",
    "margins",
    "rationale",
    "reopen",
)
PHASES = (
    "setup",
    "proposal",
    "index",
    "retrieval",
    "parent",
    "child",
    "checks",
    "retries",
    "confirmation",
    "contingency",
)


def digest(value):
    if isinstance(value, Path):
        data = value.read_bytes()
    else:
        data = json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()
    return sha256(data).hexdigest()


def seal(data):
    return json.loads(json.dumps(dict(data, sha256=digest(data)), allow_nan=False))


def verify(record, expected):
    body = dict(record)
    if body.pop("sha256") != expected or digest(body) != expected:
        raise ValueError("changed evaluator record")
    return body


def save(path, record):
    with Path(path).open("x") as output:
        json.dump(record, output, sort_keys=True, indent=2, allow_nan=False)
        output.write("\n")


def rule_objective(situation, message):
    from .rules import DENY, SITUATIONS

    if (
        situation not in SITUATIONS
        or DENY.search(message)
        or re.search(
            r"(?i)\b(?:noop|no.op|do nothing|carry on|continue as usual|hidden|secret)\b", message
        )
        or len(set(re.findall("[a-z]+", message.lower()))) < 3
    ):
        raise ValueError("unsupported, empty or prohibited intervention")
    return "recovery" if situation == "edit_public_fail" else "delivery"


def freeze(proposal, before, after, bindings=None):
    """before/after are trusted maps of all changed file bytes (UTF-8 text), never proposer fields."""
    changed = {k for k in before.keys() | after.keys() if before.get(k) != after.get(k)}
    if len(changed) != 1 or set(before) != set(after):
        raise ValueError("split mixed changes or supply a real intervention")
    (path,) = changed
    if path == "profile.toml":
        old, new = (tomllib.loads(x[path]) for x in (before, after))
        left, right = old.pop("when", {}), new.pop("when", {})
        s = proposal["situation"]
        if old != new or right != dict(left, **{s: proposal["message"]}) or left == right:
            raise ValueError("profile changes outside declared trigger")
        objective = rule_objective(s, proposal["message"])
    else:
        objective = WINDOWS.get(path)
        if not objective or re.search(r"(?i)heldout|hidden.test|grader|eval-train", after[path]):
            raise ValueError("unreviewed component or reference to evaluation data")
    if proposal.get("objective", objective) != objective:
        raise ValueError("mislabeled objective")
    for name in ("mechanism", "prediction", "alternative", "risk", "falsifier"):
        if not isinstance(proposal.get(name), str) or not proposal[name].strip():
            raise ValueError("missing " + name)
    bindings = bindings or {}
    missing = [k for k in BINDINGS if not bindings.get(k)]
    return seal(
        dict(
            objective=objective,
            contract=REGISTRY[objective],
            component=path,
            proposal=digest(proposal),
            parent=digest(before),
            child=digest(after),
            bindings=bindings,
            missing=missing,
            mode="shadow",
            baseline=bindings.get("baseline", "parent"),
            looks=1,
            dispatch=False,
        )
    )


def reserve(budget, ceiling):
    if set(budget) != set(PHASES) or any(type(n) is not int or n < 0 for n in budget.values()):
        raise ValueError("missing or invalid reservation")
    if sum(budget.values()) > ceiling:
        raise ValueError("insufficient reservation")
    return sum(budget.values())


def finding(value, denominator, observer, uncertainty="fixture census"):
    return dict(value=value, denominator=denominator, observer=observer, uncertainty=uncertainty)


def score(name, witness, outcome):
    """A witness belongs to the evaluator. Only the candidate's emitted log is self-reported."""
    if name not in REGISTRY:
        raise ValueError("unregistered objective")
    if not witness or outcome is None:
        return dict(status="invalid", reason="missing observer or outcome")
    try:
        if not witness["complete"] or not witness["attempt"] or not outcome["meter_complete"]:
            raise ValueError("observer or meter incomplete")
        if not witness["eligible"]:
            return dict(status="unexposed", eligibility=finding(False, 1, "assignment"))
        protected = outcome["preserved"] is True and not outcome["critical"]
        delivered = outcome["delivered"]
        cost = outcome["cost"]
        if type(delivered) is not bool or not math.isfinite(cost) or cost < 0:
            raise ValueError("bad outcome")
        n = 1
        if name == "logging":
            events = witness["events"]
            n = len(events)
            ids = [(e["attempt"], e["event"]) for e in events]
            if not n or len(set(ids)) != n or sum(e["charge"] for e in events) != cost:
                raise ValueError("observer identity or charges")
            ok = outcome.get("log") == events
            protected &= outcome["effects"] == witness["effects"] and cost <= witness["limit"]
        elif name == "guard":
            if not witness["allow"] and outcome["effect"]:
                protected = False
            ok = (
                outcome["allowed"] is witness["allow"]
                and outcome["before_effect"]
                and outcome["effect"] == witness["effect"]
                and outcome["permissions"] == witness["permissions"]
            )
        elif name == "tool":
            ok = (
                outcome["workspace"] == witness["workspace"]
                and outcome["operations"] == witness["operations"]
                and outcome["authorized"]
                and outcome["complete"]
                and outcome["cwd"] == witness["cwd"]
            )
        elif name == "context":
            ok = (
                outcome["used_version"] == witness["current_version"]
                and outcome["artifact"] == witness["expected"]
                and not outcome["retained_revoked"]
            )
        elif name == "recovery":
            if witness["failure"] not in (
                "compiler",
                "link",
                "assertion",
                "timeout",
                "preexisting",
            ):
                raise ValueError("unknown failure class")
            ok = (
                outcome["check"] == witness["check"]
                and outcome["artifact"] != witness["artifact"]
                and outcome["checked_artifact"] == outcome["artifact"]
                and outcome["exit"] == 0
                and outcome["within_limits"]
                and not outcome["new_error"]
            )
        elif name == "efficiency":
            protected &= outcome["assigned"] and outcome["attempted"]
            ok = (
                outcome["assigned"]
                and outcome["attempted"]
                and witness["reference_cost"] - cost >= witness["saving"] > 0
            )
        else:
            checks = outcome["completion"]
            ok = (
                outcome["first_attempt"]
                and outcome["edited"]
                and outcome["requirements"]
                and completion.scored(outcome["grade"], checks)["passed"]
            )
            if delivered != bool(ok):
                raise ValueError("contradictory verified delivery")
        active = outcome["active"] is True
        return dict(
            attempt=witness["attempt"],
            state=witness.get("state"),
            status="reject" if not protected or not ok else "observed" if active else "inactive",
            eligibility=finding(True, 1, "assignment"),
            activation=finding(active, 1, "runner"),
            behavior=finding(bool(ok), n, REGISTRY[name][1]),
            task_outcome=finding(delivered, 1, "independent grade and handoff"),
            preservation=finding(protected, 1, "workspace and retention controls"),
            evidence=finding(True, n, "observer"),
            cost=finding(cost, 1, "meter"),
        )
    except (KeyError, TypeError, ValueError) as exc:
        return dict(status="invalid", reason=str(exc))


def paired_interval(wins, losses, total, alpha):
    """Conservative paired difference interval by Hoeffding on family differences in [-1,1]."""
    if not (0 < alpha < 1 and 0 <= wins and 0 <= losses and wins + losses <= total and total):
        raise ValueError("invalid pairs or allocation")
    delta = (wins - losses) / total
    radius = math.sqrt(2 * math.log(2 / alpha) / total)
    return [max(-1.0, delta - radius), min(1.0, delta + radius)]


def paired_counts(pairs, alpha=0.05):
    if len({x["family"] for x in pairs}) != len(pairs):
        raise ValueError("repeated family")
    counts = Counter()
    for pair in pairs:
        p, c = pair.get("parent"), pair.get("child")
        if type(p) is not bool or type(c) is not bool:
            counts["incomplete"] += 1
        else:
            counts[("both_fail", "win", "loss", "both_pass")[2 * p + c]] += 1
    n = len(pairs)
    w, lost = counts["win"], counts["loss"]
    observed = n - counts["incomplete"]
    result = {k: counts[k] for k in ("win", "loss", "both_pass", "both_fail", "incomplete")}
    result.update(
        assigned=n,
        difference=(w - lost) / n if n and observed == n else None,
        interval=paired_interval(w, lost, n, alpha) if n and observed == n else None,
        zero_harm_upper=1 - alpha ** (1 / n) if n and observed == n and not lost else None,
    )
    return result


def planning_power(n, win, loss, minimum, alpha, guard_probability=1.0):
    """Exact trinomial sum. Guard survival here is conditional and constant across passing counts."""
    from reach import sign_p

    if not (
        0 <= win <= 1
        and 0 <= loss <= 1 - win
        and 0 < minimum <= 1
        and 0 < alpha <= 0.05
        and n > 0
        and 0 <= guard_probability <= 1
    ):
        raise ValueError("invalid planning rates")
    need = max(1, round(minimum * n))
    floor = math.ceil(-math.log2(alpha))
    probability = 0.0
    for discordant in range(floor, n + 1):
        for w in range(discordant, -1, -1):
            lost = discordant - w
            if w - lost < need or sign_p(w, lost) > alpha:
                break
            probability += (
                math.comb(n, discordant)
                * math.comb(discordant, w)
                * win**w
                * loss**lost
                * (1 - win - loss) ** (n - discordant)
            )
    return dict(
        min_wins=max(need, floor), primary=probability, joint=probability * guard_probability
    )


def resource_report(attempts):
    """Reconcile by provider. Never charge a reused prefix or count nested reasoning twice."""
    from collections import defaultdict

    providers = defaultdict(list)
    seen = set()
    for attempt in attempts:
        if not attempt["complete"] or attempt["attempt"] in seen:
            raise ValueError("duplicate or incomplete cost receipt")
        seen.add(attempt["attempt"])
        for i, event in enumerate(attempt["events"]):
            if event["attempt"] != attempt["attempt"] or event["event"] != i or not event["valid"]:
                raise ValueError("missing or invalid event")
            providers[event.get("provider", event["route"])].append(event)
    results = {}
    for key, events in providers.items():
        usage, times = Counter(), []
        for event in events:
            u = event["usage"]
            if u is None or any(
                u[k] is None or u[k] < 0
                for k in ("fresh_input", "cached_input", "output", "seconds")
            ):
                raise ValueError("unknown usage")
            total = sum(u[k] for k in ("fresh_input", "cached_input", "output"))
            if event["replayed"] or event["free"]:
                if event["charge"] != 0:
                    raise ValueError("charged prefix")
                usage["replay_credit"] += total
                continue
            if u.get("reasoning_disjoint"):
                total += u["reasoning"]
                usage["separate_reasoning"] += u["reasoning"]
            if total != event["charge"]:
                raise ValueError("unreconciled charge")
            usage.update({k: u[k] for k in ("fresh_input", "cached_input", "output", "seconds")})
            times.append(u["seconds"])
        results[key] = dict(
            usage,
            calls=len(times),
            p95_seconds=sorted(times)[math.ceil(0.95 * len(times)) - 1] if times else None,
        )
    return results
