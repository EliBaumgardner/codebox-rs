"""Fixed-look, all-area development decisions for verified first delivery.

The same arithmetic operates on a single controller panel and vectors of simulated
panels. There is no simulator scenario, proposal text or risk label in the test.
"""

from functools import lru_cache
from math import ceil, isfinite, log2

from .validation_receipts import AREAS

HORIZONS = (3, 10, 25, 50, 100)
LANES = ("recursive", "fixed")
ALPHA = 0.05
MINIMUM = 0.02
PROTECTED = 96
SCREEN = 128


def allocation(horizon, round_index):
    if horizon not in HORIZONS or not 0 <= round_index < horizon:
        raise ValueError("unplanned comparison")
    # Reserve half for the designated first opportunity, split the rest equally.
    return ALPHA / (2 * len(LANES) * (1 if round_index == 0 else horizon - 1))


@lru_cache(maxsize=64)
def critical(n, alpha):
    """First winning count passing a one-sided exact sign test for each possible discordance."""
    import numpy as np
    from scipy.stats import binom

    d = np.arange(n + 1)
    cut = binom.isf(alpha, d, 0.5).astype(int) + 1
    # Verify the boundary on both sides, including impossible small samples.
    if np.any(binom.sf(cut - 1, d, 0.5) > alpha) or np.any(binom.sf(cut - 2, d, 0.5) <= alpha):
        raise ArithmeticError("ambiguous binomial boundary")
    cut.flags.writeable = False
    return cut


def preflight(n, horizon, families, token_cap, available_tokens, overhead):
    """Per candidate, excluding any reused prefix. Three arms cover parent, child and H0."""
    if (
        set(families) != set(AREAS)
        or any(
            type(x) is not int or x < 0
            for x in (n, token_cap, available_tokens, overhead, *families.values())
        )
        or not token_cap
        or not n
    ):
        raise ValueError("invalid resources")
    floor = ceil(-log2(allocation(horizon, horizon - 1)))
    needed = n + SCREEN + PROTECTED // len(AREAS)
    missing = {a: max(0, needed - families[a]) for a in AREAS}
    reserve = 3 * len(AREAS) * needed * token_cap + overhead
    return dict(
        min_wins_per_area=floor,
        shortfall=missing,
        required_per_area=needed,
        reservation=reserve,
        available_tokens=available_tokens,
        feasible=n >= floor and not any(missing.values()) and reserve <= available_tokens,
    )


def screen(net, broken, complete, charged, ceiling):
    """Only negative decisions at screening. Confirmation uses new independent families."""
    return (net >= 0) & (broken == 0) & complete & (charged <= ceiling)


def decide(
    wins,
    losses,
    root_net,
    parent_passes,
    parent_cost,
    child_cost,
    *,
    n,
    horizon,
    round_index,
    screened,
    complete,
    spend,
    ceiling,
):
    """Final axis is area. A single true area null suffices to preclude the joint claim."""
    import numpy as np

    w, lost, root = map(np.asarray, (wins, losses, root_net))
    if (
        w.ndim == 0
        or w.shape[-1] != len(AREAS)
        or w.shape != lost.shape
        or w.shape != root.shape
        or any(x.dtype.kind not in "iu" for x in (w, lost, root))
        or np.any(w < 0)
        or np.any(lost < 0)
        or np.any(w + lost > n)
        or np.any(abs(root) > n)
    ):
        raise ValueError("invalid area totals")
    alpha = allocation(horizon, round_index)
    passed = (w >= critical(n, alpha)[w + lost]).all(axis=-1)
    gain = (w - lost).sum(axis=-1)
    child_passes = parent_passes + gain
    price = (
        (child_cost > 0)
        & (parent_cost > 0)
        & (spend <= ceiling)
        & np.where(
            parent_passes == 0,
            child_cost <= parent_cost,
            child_cost * parent_passes <= parent_cost * child_passes,
        )
    )
    if np.any(parent_passes < lost.sum(axis=-1)) or np.any(
        parent_passes > n * len(AREAS) - w.sum(axis=-1)
    ):
        raise ValueError("impossible pass count")
    return (
        passed
        & (gain >= ceil(n * len(AREAS) * MINIMUM))
        & (root >= 0).all(axis=-1)
        & price
        & screened
        & complete
    )


def audited_panel(rows, schedule, *, n, horizon, round_index, ceiling):
    """Only evaluator-normalized, verified receipts may enter this offline decision."""
    from collections import Counter
    from .objectives import paired_counts

    if not isfinite(ceiling) or ceiling <= 0 or n <= 0:
        raise ValueError("invalid budget")
    expected = {r["family"]: r for r in schedule}
    if len(expected) != len(schedule) or len(rows) != len(schedule):
        raise ValueError("incomplete or repeated family")
    counts, wins, losses, root = Counter(), Counter(), Counter(), Counter()
    prices, ids, pairs = Counter(), set(), []
    spend = parent_passes = pilot_net = broken = 0
    for row in rows:
        family = row["family"]
        assignment = expected.pop(family, None)
        if not assignment or assignment != {
            k: row[k] for k in ("family", "area", "state", "phase")
        }:
            raise ValueError("changed assignment")
        phase, area = row["phase"], row["area"]
        counts[phase, area] += 1
        for side in ("parent", "child", "root"):
            arm = row[side]
            if (
                not arm["attempt"]
                or arm["attempt"] in ids
                or not row["state"]
                or arm["state"] != row["state"]
                or type(arm["verified"]) is not bool
                or arm["complete"] is not True
                or type(arm["tokens"]) is not int
                or arm["tokens"] <= 0
            ):
                raise ValueError("unverified arm or charge")
            ids.add(arm["attempt"])
            spend += arm["tokens"]
            if phase == "confirmation":
                prices[side] += arm["tokens"]
        p, c, h = (row[k]["verified"] for k in ("parent", "child", "root"))
        if phase == "screen":
            pilot_net += c - p
        elif phase == "protected":
            broken += not (p and c and h)
        elif phase == "confirmation":
            wins[area] += c and not p
            losses[area] += p and not c
            root[area] += c - h
            parent_passes += p
            pairs.append(dict(family=family, parent=p, child=c))
    if counts != Counter(
        {
            (phase, area): count
            for area in AREAS
            for phase, count in (
                ("screen", SCREEN),
                ("protected", PROTECTED // len(AREAS)),
                ("confirmation", n),
            )
        }
    ):
        raise ValueError("incomplete coverage")
    ok = screen(pilot_net, broken, True, spend, ceiling)
    passed = decide(
        *[[part[a] for a in AREAS] for part in (wins, losses, root)],
        parent_passes,
        prices["parent"],
        prices["child"],
        n=n,
        horizon=horizon,
        round_index=round_index,
        screened=ok,
        complete=True,
        spend=spend,
        ceiling=ceiling,
    )
    return dict(
        decision="nominate" if passed else "hold",
        gains=dict(wins),
        losses=dict(losses),
        root_net=dict(root),
        charged=spend,
        prices=dict(prices),
        protected_losses=broken,
        paired=paired_counts(pairs, allocation(horizon, round_index)),
        inherit=False,
    )
