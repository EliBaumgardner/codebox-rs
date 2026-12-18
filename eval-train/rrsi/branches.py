"""Development-only tournament. The immutable incumbent is always H0.

The provider receives only frozen candidate identifiers, never latent effects.
Private scoring happens strictly after locking one finalist. No live entry point.
"""

from dataclasses import dataclass
from paired import rule

ROOT = "H0"
K = 3
ALPHA = 0.05
LANES = ("strict_fixed", "strict_recursive", "branch_fixed", "branch_recursive")
PANELS = {"screen": 12, "recheck": 24, "validation": 24, "confirmation": 300}
# Two cohorts, four proposals, up to two independent mechanisms per cohort.
# One protected family per non-private panel is priced separately.
LIMIT = 2 * (5 * 13 + 3 * 25) * K + 5 * 25 * K + 2 * 300 * K


@dataclass(frozen=True)
class Attempt:
    name: str
    base: str
    mechanism: str
    active: bool = True


@dataclass(frozen=True)
class Score:
    """One matched vector of verified pass counts and its complete charge."""

    counts: tuple
    protected: int
    tokens: int
    wrong: int
    missing: int
    seconds: float
    violation: bool = False

    def validate(self, size, anchored):
        from math import isfinite

        if (
            len(self.counts) != size
            or any(type(n) != int or not 0 <= n <= K for n in self.counts)
            or type(self.protected) != int
            or not 0 <= self.protected <= K * anchored
            or any(type(n) != int or n < 0 for n in (self.wrong, self.missing))
            or sum(self.counts) + self.protected + self.wrong + self.missing
            != (size + anchored) * K
            or type(self.tokens) != int
            or self.tokens <= 0
            or not isfinite(self.seconds)
            or self.seconds <= 0
            or self.violation
        ):
            raise ValueError("invalid grade, safety or usage")


def delta(base, child):
    return [b - a for a, b in zip(base.counts, child.counts, strict=True)]


def ranked(scores, proposals, tolerance, strict, stage, *, defer_cost=False):
    """Return reversible research choices, never a trusted parent transition."""
    h0 = scores[ROOT]
    reasons = {}
    eligible = []
    for item in proposals:
        candidate = scores[item.name]
        changes = delta(h0, candidate)
        margin = sum(changes)
        if not item.active:
            hold = "inactive"
        elif candidate.protected < h0.protected:
            hold = "protected loss"
        elif not defer_cost and candidate.tokens > h0.tokens:
            hold = "increased tokens"
        elif margin < (0 if strict else -tolerance * len(changes) * K - 1e-9):
            hold = "below floor"
        elif (
            strict
            and stage == "recheck"
            and rule.screen(changes, K, ALPHA, True, proposals=4 * len(LANES)) != "gain"
        ):
            hold = "no paired signal"
        else:
            hold = None
            eligible.append((-margin, candidate.tokens, item.name, item))
        reasons[item.name] = hold
    keep = []
    seen = set()
    for _, _, _, item in sorted(eligible):
        if item.mechanism in seen or len(keep) >= 2:
            reasons[item.name] = "duplicate mechanism or capacity"
        else:
            keep.append(item)
            seen.add(item.mechanism)
    return keep, reasons


def lock(scores):
    """Match campaign.select for one validation split plus protected checks."""
    base = scores[ROOT]
    choices = []
    for name, data in scores.items():
        if name == ROOT:
            continue
        diff = delta(base, data)
        if (
            sum(diff) > 0
            and min(diff) >= 0
            and data.protected >= base.protected
            and data.tokens <= base.tokens
        ):
            choices.append((-sum(diff), data.tokens, name))
    return min(choices)[2] if choices else ROOT


def tournament(provider, lane, tolerance, *, review=None):
    if lane not in LANES or not 0 <= tolerance <= 1:
        raise ValueError("invalid design")
    log = []
    history = []
    used = set()
    slots = tokens = wrong = missing = 0
    seconds = 0.0

    def measure(stage, round_id, items):
        nonlocal slots, tokens, wrong, missing, seconds
        ids = [ROOT] + [x.name for x in items]
        anchored = int(stage != "confirmation")
        size = PANELS["validation" if stage in ("fresh", "repeat") else stage]
        count = (size + anchored) * K * len(ids)
        if slots + count > LIMIT:
            raise ValueError("solver ceiling")
        slots += count
        block, scores = provider.measure(stage, round_id, tuple(ids))
        if (
            set(scores) != set(ids)
            or len(block) != size
            or len(set(block)) != size
            or used.intersection(block)
        ):
            raise ValueError("overlapping or incomplete block")
        used.update(block)
        for score in scores.values():
            score.validate(size, anchored)
            tokens += score.tokens
            seconds += score.seconds
            wrong += score.wrong
            missing += score.missing
        if anchored and scores[ROOT].protected != K:
            raise ValueError("unstable protected control")
        return scores

    survivors = []
    archive = []
    for i in range(2):
        bases = [x.name for x in survivors] if lane.endswith("recursive") else []
        bases += [ROOT] * (4 - len(bases))
        cohort = tuple(provider.propose(i, tuple(bases), tuple(history)))
        if (
            len(cohort) != 4
            or len({x.name for x in cohort}) != 4
            or any(
                x.base != b
                or not x.mechanism
                or not x.name
                or x.name == ROOT
                or x.name in {a.name for a in history}
                for x, b in zip(cohort, bases)
            )
        ):
            raise ValueError("invalid proposal lineage")
        history.extend(cohort)
        survivors = cohort
        for stage in ("screen", "recheck"):
            if not survivors:
                break
            scores = measure(stage, i, survivors)
            keep, holds = ranked(
                scores,
                survivors,
                tolerance,
                lane.startswith("strict"),
                stage,
                defer_cost=review is not None and review.defer_cost,
            )
            log.append(
                dict(stage=stage, cohort=i, kept=[x.name for x in keep], holds=holds)
            )
            survivors = keep
        archive.extend(survivors)
    finalist = ROOT
    if archive and review is not None:
        finalist = review.select(archive, measure)
    elif archive:
        scores = measure("validation", 2, archive)
        finalist = lock(scores)
    provider.freeze(finalist)
    signal = nomination = False
    diff = 0
    if finalist != ROOT:
        item = next(x for x in archive if x.name == finalist)
        fresh = measure("confirmation", 3, [item])
        changes = delta(fresh[ROOT], fresh[finalist])
        diff = sum(changes) / (K * len(changes))
        signal = rule.screen(changes, K, ALPHA, True, proposals=1) == "gain"
        nomination = signal and fresh[finalist].tokens <= fresh[ROOT].tokens
    return dict(
        trusted=ROOT,
        finalist=finalist,
        signal=signal,
        nomination=nomination,
        confirmed_delta=diff,
        decisions=log,
        history=history,
        slots=slots,
        tokens=tokens,
        wrong=wrong,
        missing=missing,
        seconds=seconds,
        production=False,
    )
