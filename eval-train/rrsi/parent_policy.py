"""One evidence-only round. No builders, outcomes from future rounds or release access."""

from dataclasses import dataclass
from math import log, log1p, isfinite
from paired.rule import PLANNING_GAIN
from . import selection, winner, winner_native
from .validation_receipts import AREAS

POLICIES = ("paired", "immediate", "followup")
CHECKS = ("weakest", "balanced", "uncertain", "retention")
ARMS = ("parent", "child", "baseline")


@dataclass(frozen=True)
class Panel:
    areas: tuple
    grades: dict

    @classmethod
    def verified(cls, tasks, rows, cap, *, common=False, paired=False):
        """Normalize audited native rows using the same three-repeat grading as winner."""
        arms = (*ARMS, "best") if common else (ARMS[:2] if paired else ARMS)
        if len({t["family"] for t in tasks}) != len(tasks) or len({t["id"] for t in tasks}) != len(
            tasks
        ):
            raise ValueError("duplicate family or task")
        if common and not any(t["protected"] for t in tasks):
            raise ValueError("missing protection")
        regular = sorted(
            (t for t in tasks if not t["protected"]),
            key=lambda t: (AREAS.index(t["area"]), t["id"]),
        )
        g = winner_native.grades(tasks, arms, rows, cap)
        # Common screen includes protected spend under the original strict control.
        if common:
            g = {
                a: winner.Grade(
                    x.counts, sum(r["tokens"] for r in rows if r["arm"] == a), x.protected_ok
                )
                for a, x in g.items()
            }
        return cls(tuple(t["area"] for t in regular), g)

    def validate(self, arms):
        if set(self.grades) != set(arms) or not self.areas or set(self.areas) - set(AREAS):
            raise ValueError("panel composition")
        for grade in self.grades.values():
            grade.validate(len(self.areas))

    def diff(self, ref):
        return tuple(
            b - a for a, b in zip(self.grades[ref].counts, self.grades["child"].counts, strict=True)
        )


def allocate(panel, check, count):
    """Choose recheck work before drawing any of its outcomes."""
    if check not in CHECKS or count < 0:
        raise ValueError("recheck plan")
    values = panel.diff("parent")
    scores = {a: sum(x for area, x in zip(panel.areas, values) if a == area) for a in AREAS}
    if check == "weakest":
        return (min(scores, key=scores.get),) * count
    order = (
        AREAS
        if check in ("balanced", "retention")
        else sorted(AREAS, key=lambda a: (scores[a], a))[:2]
    )
    return tuple(sorted((order[i % len(order)] for i in range(count)), key=AREAS.index))


def retention(deltas, alpha, margin):
    # A prespecified product of nonnegative bets on independent bounded family
    # contrasts. Under conditional mean <= -margin each factor has mean <= 1.
    # Require evidence on every area, with no choice of the best endpoint.
    return sum(log1p(v / 3 + margin) for v in deltas) >= -log(alpha)


def decide(
    state,
    name,
    common,
    fresh,
    extra,
    *,
    policy,
    check,
    alpha,
    tolerance,
    margin,
    inherit,
    can_extend,
):
    if (
        policy not in POLICIES
        or check not in CHECKS
        or not 0 < alpha <= 0.05
        or not 0 <= tolerance <= 1
        or not 0 < margin < 1
        or not isfinite(state["high"])
        or name in state["accepted"]
        or name == state["parent"]
    ):
        raise ValueError("round definition")
    common.validate((*ARMS, "best"))
    strict = policy == "paired"
    fresh.validate(ARMS[:2] if strict else ARMS)
    g = common.grades
    scores = {a: sum(v.counts) / (3 * len(common.areas)) for a, v in g.items()}
    if extra:
        extra.validate(ARMS)
        if strict or extra.areas != allocate(fresh, check, len(extra.areas)):
            raise ValueError("wrong recheck")
    protection = any(
        not v.protected_ok for p in (common, fresh, extra) if p for v in p.grades.values()
    )
    before, after = (fresh.grades[a] for a in ARMS[:2])
    d = fresh.diff("parent")
    gain = sum(d) / (3 * len(d))
    p = winner.probability(d)
    reasons = []
    losses = []
    if protection:
        reasons.append("protected")
    if strict:
        refs = ("baseline", "parent", "best")
        reasons += selection.common_holds(
            scores,
            state["high"],
            tolerance,
            dict.fromkeys(refs, False),
            {a: g["child"].tokens > g[a].tokens for a in refs},
            False,
        )
        if after.tokens > before.tokens:
            reasons.append("increased tokens")
    else:
        if any(fresh.areas.count(a) * 6 != len(d) for a in AREAS):
            raise ValueError("unbalanced primary")
        if scores["child"] < max(state["high"], scores["baseline"], scores["best"]) - tolerance:
            reasons.append("historical floor")
        if not selection.efficient(
            sum(before.counts), sum(after.counts), before.tokens, after.tokens
        ):
            reasons.append("price")
        for ref in ("parent", "baseline"):
            contrasts = fresh.diff(ref)
            more = extra.diff(ref) if extra else ()
            if ref == "baseline" and sum(contrasts) < -3 * len(d) * tolerance:
                reasons.append("cumulative loss")
            for area in AREAS:
                xs = [v for a, v in zip(fresh.areas, contrasts) if a == area]
                ys = [v for a, v in zip(extra.areas, more) if a == area] if extra else []
                if sum(xs) < 0 and (
                    sum(ys) < 0 or winner.probability([-v for v in xs]) <= alpha / 6
                ):
                    reasons.append("area harm")
                if not retention(xs + ys, alpha, margin):
                    losses.append(ref + "/" + area)
    hard = bool(reasons)
    if check == "retention" and losses:
        reasons.append("retention unresolved")
    if gain < PLANNING_GAIN or p > alpha:
        reasons.append("quality unresolved")
    sandbox = (
        policy == "followup"
        and not hard
        and gain > 0
        and scores["child"] >= scores["parent"]
        and not (gain >= PLANNING_GAIN and p <= alpha)
    )
    common_vote = dict(scores=scores, holds=[] if sandbox else sorted(set(reasons)))
    paired = dict(
        signal="gain" if not reasons else "unresolved",
        nominate=not reasons,
        holds=[],
        sandbox=sandbox,
    )
    result = selection.advance(
        state, name, common_vote, paired, inherit=inherit, can_extend=can_extend
    )
    result.update(
        reasons=sorted(set(reasons)), p=p, gain=gain, uncertain=losses, lost=sum(x < 0 for x in d)
    )
    return result


def finalist(accepted, grades):
    """Identical validation ranking for both modes. H0 wins a tie."""
    if set(grades) != {"H0", *accepted}:
        raise ValueError("unlocked validation pool")
    root = grades["H0"]
    for g in grades.values():
        g.validate(len(root.counts))
    if not root.protected_ok:
        raise ValueError("invalid validation control")
    eligible = [
        a
        for a in accepted
        if grades[a].protected_ok
        and sum(grades[a].counts) > sum(root.counts)
        and selection.efficient(
            sum(root.counts), sum(grades[a].counts), root.tokens, grades[a].tokens
        )
    ]
    return min(eligible, key=lambda a: (-sum(grades[a].counts), grades[a].tokens, a), default="H0")


def staged_panels(source, i, name, state, design, can_follow):
    """Reject when no unseen grade can change the transition. Never accept early."""
    parent = state["parent"]
    common = source.common_panel(i, name, parent, state["best"])
    common.validate((*ARMS, "best"))
    if len(common.areas) != design["common"]:
        raise ValueError("common panel size drift")
    g = common.grades
    scores = {a: sum(v.counts) / (3 * len(common.areas)) for a, v in g.items()}
    if not all(x.protected_ok for x in g.values()):
        return common, None, "protected"
    if (
        scores["child"]
        < max(state["high"], scores["baseline"], scores["best"]) - design["tolerance"]
    ):
        return common, None, "historical floor"
    pair = source.pair_panel(i, name, parent)
    pair.validate(ARMS[:2])
    if len(pair.areas) != design["primary"] or any(
        pair.areas.count(a) * 6 != len(pair.areas) for a in AREAS
    ):
        raise ValueError("unbalanced primary")
    old, new = pair.grades["parent"], pair.grades["child"]
    if not old.protected_ok or not new.protected_ok:
        return common, pair, "protected"
    if not selection.efficient(sum(old.counts), sum(new.counts), old.tokens, new.tokens):
        return common, pair, "price"
    delta = pair.diff("parent")
    gain = sum(delta) / (3 * len(delta))
    eligible = can_follow and gain > 0 and scores["child"] >= scores["parent"]
    if not eligible and (
        gain < PLANNING_GAIN or winner.probability(delta) > design["alpha"] / (4 * design["rounds"])
    ):
        return common, pair, "quality unresolved"
    return common, source.complete_panel(i, pair), None


def search(source, design, policy, recursive):
    """The provider can supply scripted native rows or synthetic panels, never truth to decide()."""
    state = dict(parent="H0", best="H0", accepted=[], high=source.baseline)
    tentative = None
    rounds = []
    parents = {}
    for i in range(design["rounds"]):
        parent = state["parent"]
        base = tentative or parent
        tentative = None
        name = source.freeze(i, base)
        if not name or name == "H0" or name in parents:
            raise ValueError("candidate identity reused")
        parents[name] = parent
        stop = None
        can_extend = base == parent and i + 1 < design["rounds"]
        if design.get("staged") and policy != "paired":
            common, fresh, stop = staged_panels(
                source, i, name, state, design, recursive and can_extend and policy == "followup"
            )
        else:
            common, fresh = source.compare(i, name, parent, state["best"])
        if stop:
            # Only the decisive reason is observed. Leave unmeasured outcomes unknown.
            result = selection.advance(
                state, name, dict(holds=[stop]), None, inherit=recursive, can_extend=False
            )
            result.update(reasons=[stop], uncertain=[], p=None, gain=None, lost=None)
        else:
            if len(common.areas) != design["common"] or len(fresh.areas) != design["primary"]:
                raise ValueError("panel size drift")
            extra = None
            if policy != "paired" and design["recheck"]:
                areas = allocate(fresh, design["check"], design["recheck"])
                extra = source.recheck(i, name, parent, areas)
                if extra.areas != areas:
                    raise ValueError("recheck drift")
            result = decide(
                state,
                name,
                common,
                fresh,
                extra,
                policy=policy,
                check=design["check"],
                alpha=design["alpha"] / (design["rounds"] * 4),
                tolerance=design["tolerance"],
                margin=design["margin"],
                inherit=recursive,
                can_extend=base == parent and i + 1 < design["rounds"],
            )
        if result["provisional"]:
            tentative = name
        record = dict(index=i, base=base, parent=parent, name=name, **result)
        source.record(record)
        rounds.append(record)
        state = result["state"]
    accepted = state["accepted"]
    chosen = finalist(accepted, source.validation(["H0", *accepted])) if accepted else "H0"
    return dict(
        rounds=rounds,
        finalist=chosen,
        last=state["parent"],
        accumulated=recursive and chosen != "H0" and parents[chosen] != "H0",
    )


class Replay:
    """Read immutable verified native receipts without constructing a funded Runtime."""

    offline_only = True

    def __init__(self, baseline, records, validation, journal, cap=200000):
        self.baseline = baseline
        self.records = records
        self.final = validation
        self.journal = journal
        self.cap = cap
        self.seen = set()
        self.families = set()
        self.common = None
        self.cases = set()

    def freeze(self, i, base):
        from promotion.common import valid_hash, fingerprint

        r = self.records[i]
        if r["base"] != base:
            raise ValueError("wrong edit base")
        version = valid_hash(r["sha256"])
        if version in self.seen:
            raise ValueError("reused binary")
        self.seen.add(version)
        self.journal.once(f"freeze/{i}", fingerprint(r), lambda: dict(version=version, base=base))
        return version

    def consume(self, block):
        tasks, rows = block
        families = {t["family"] for t in tasks}
        if self.families.intersection(families) or len(tasks) != len(families):
            raise ValueError("reused family")
        cases = {t.get("case", t["id"]) for t in tasks}
        if self.cases.intersection(cases) or len(cases) != len(tasks):
            raise ValueError("reused starter")
        self.cases.update(cases)
        self.families.update(families)
        return tasks, rows

    def compare(self, i, name, parent, best):
        r = self.records[i]
        if r["parent"] != parent or r["best"] != best:
            raise ValueError("comparison reference drift")
        common = Panel.verified(*r["common"], self.cap, common=True)
        if self.common is None:
            self.consume(r["common"])
            self.common = r["common"][0]
        elif r["common"][0] != self.common:
            raise ValueError("common panel drift")
        fresh = Panel.verified(
            *self.consume(r["fresh"]), self.cap, paired=r.get("policy") == "paired"
        )
        return common, fresh

    def recheck(self, i, name, parent, areas):
        return Panel.verified(*self.consume(self.records[i]["recheck"]), self.cap)

    def record(self, row):
        from promotion.common import fingerprint

        stored = self.journal.once(f"parent/{row['index']}", fingerprint(row), lambda: row)
        if stored != row:
            raise ValueError("decision replay mismatch")

    def validation(self, names):
        from promotion.common import fingerprint

        self.journal.once("validation", fingerprint(self.final), lambda: dict(names=names))
        tasks, rows = self.consume(self.final)
        return winner_native.grades(tasks, names, rows, self.cap)
