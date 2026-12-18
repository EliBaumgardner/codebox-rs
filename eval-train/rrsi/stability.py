"""One reversible development step, distinct from a confirmed gain."""

from collections import Counter
from dataclasses import dataclass
from math import isfinite


def validate(study):
    targets = study["config"].get("target_families")
    if "stability" not in study["config"]["policies"]:
        if "target_families" in study["config"]:
            raise ValueError("targets require the stability policy")
        return
    if (
        not isinstance(targets, list)
        or not targets
        or not all(isinstance(f, str) and f.strip() for f in targets)
    ):
        raise ValueError("declare target families before dispatch")
    focus = set(targets)
    panels = [
        [t for t in study["plan"]["tasks"] if t["split"] == "evolve"],
        *study["blocks"],
    ]
    available = {t["family"] for panel in panels for t in panel}
    if len(focus) != len(targets) or not focus <= available:
        raise ValueError("duplicate, unknown or protected target")
    counts = []
    for panel in panels:
        count = sum(t["family"] in focus for t in panel)
        if not 0 < count < len(panel):
            raise ValueError("each panel needs target and other families")
        counts.append(count)
    if len(set(counts)) != 1:
        raise ValueError("target counts must match the frozen simulation")
    study["target_count"] = counts[0]


@dataclass(frozen=True)
class Panel:
    target: int
    other: int
    attempts: int
    parent_tokens: int
    child_tokens: int
    lost: tuple = ()
    delivery_loss: bool = False
    parent_passes: int | None = None

    @classmethod
    def measured(cls, rows, tasks, targets, repeats):
        families = {t["id"]: t["family"] for t in tasks if not t["protected"]}
        old = {}
        new = {}
        cost = Counter()
        incomplete = Counter()
        for r in rows:
            if r["arm"] not in ("parent", "child") or r["task"] not in families:
                continue
            if (
                type(r["tokens"]) is not int
                or r["tokens"] <= 0
                or r["status"] not in ("pass", "fail", "missing_edit")
                or r["passed"] is not (r["status"] == "pass")
                or r.get("over_reference")
            ):
                raise ValueError("invalid scoped grade or cost")
            key = families[r["task"]], r["repeat"]
            outcomes = old
            if r["arm"] == "child":
                outcomes = new
            if key in outcomes or r.get("receipt") is False or r.get("hard_failure"):
                raise ValueError("invalid matched evidence")
            outcomes[key] = r["passed"]
            cost[r["arm"]] += r["tokens"]
            incomplete[r["arm"]] += int(
                r["status"] == "missing_edit"
                or r.get("handoff", "answered") != "answered"
            )
        expected = {(f, i) for f in families.values() for i in range(repeats)}
        focus = set(families.values()).intersection(targets)
        if (
            not focus
            or len(focus) == len(families)
            or set(old) != expected
            or set(new) != expected
        ):
            raise ValueError("missing target or comparison evidence")
        losses = tuple(sorted((f, i) for (f, i) in old if old[f, i] and not new[f, i]))
        delta = {key: new[key] - old[key] for key in old}
        gain = sum(value for (family, _), value in delta.items() if family in focus)
        return cls(
            gain,
            sum(delta.values()) - gain,
            len(old),
            cost["parent"],
            cost["child"],
            losses,
            incomplete["child"] > incomplete["parent"],
            sum(old.values()),
        )


def review(first, fresh, tolerance, saving):
    if not 0 <= tolerance <= 1 or not 0 < saving < 1:
        raise ValueError("invalid stability contract")
    holds = []
    regressions = []
    panels = (first, fresh)
    for block in panels:
        if block.attempts <= 0 or any(
            not isfinite(t) or t <= 0 for t in (block.parent_tokens, block.child_tokens)
        ):
            raise ValueError("missing price or sample")
        if (block.target + block.other) / block.attempts < -tolerance:
            regressions.append("outside stability range")
        if block.target < 0:
            regressions.append("target decline")
        if block.delivery_loss:
            regressions.append("more incomplete deliveries")
    if first.other < 0 and fresh.other < 0:
        regressions.append("repeated decline outside target")
    holds.extend(regressions)
    before = first.parent_tokens + fresh.parent_tokens
    after = first.child_tokens + fresh.child_tokens
    from .selection import efficient

    repeated = all(
        p.parent_passes is not None and p.target + p.other > 0 for p in panels
    )
    affordable = after <= before
    if all(p.parent_passes is not None for p in panels):
        old = sum(p.parent_passes for p in panels)
        new = old + sum(p.target + p.other for p in panels)
        affordable = efficient(old, new, before, after)
    if not affordable:
        holds.append("increased cost per verified repair")
    gains = (first.target > 0 and fresh.target > 0) or repeated
    savings = all(
        (p.parent_tokens - p.child_tokens) / p.parent_tokens >= saving for p in panels
    )
    if not gains and not savings:
        holds.append("no repeated target gain or saving")
    return dict(
        eligible=not holds,
        repeated_gain=repeated,
        holds=holds,
        regressions=regressions,
        target=[p.target for p in panels],
        other=[p.other for p in panels],
        savings=savings,
        tokens=[before, after],
        losses=[list(map(list, p.lost)) for p in panels],
    )
