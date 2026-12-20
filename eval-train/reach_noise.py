"""How much a run's grade changes when the unchanged parent is continued from the same saved state, learned
across generations instead of measured once up front (generation-cost.md, Phases 2 and 4).

A situation is the state a stored run was in when the candidate's first request differed (reach.state or
reach.label of the reply before it; "start" when the very first request differed). For each model and
situation two rates are kept as Beta posteriors:

    lose  chance a stored pass fails when the parent is continued again from that state
    gain  chance a stored failure passes when the parent is continued again from that state

Each starts from a weak prior and is updated by paired parent continuations that a generation runs anyway
(`reach.py continue --pair-parent`). Everything here is plain arithmetic on counts; no model is called.
"""

import json
from math import comb, exp, lgamma, log
from pathlib import Path
import random

# Measured on Luna by the unchanged-harness control of 2026-12-18 (reach-control-20261218), from the state
# after the first reply: (stored passes, of which failed again, stored failures, of which passed again).
LUNA = {
    "edit_public_pass_finding": (15, 0, 3, 0),
    "edit_public_fail": (8, 3, 2, 0),
    "tools_no_edit": (2, 1, 0, 0),
}
WEIGHT = 2.0       # pseudo-observations another model's rates carry
JEFFREYS = 0.5     # added to both Beta parameters so that 0 of n is never read as impossible
NARROW = 0.25      # a 90% interval narrower than this no longer needs every reached run paired
FLOOR = 0.1        # pairing never stops altogether: a drifting model must still show up


def beta_quantile(a, b, q, steps=60):
    """Quantile of Beta(a, b) by bisection on the regularized incomplete beta function."""
    lo, hi = 0.0, 1.0
    for _ in range(steps):
        mid = (lo + hi) / 2
        if _ibeta(a, b, mid) < q:
            lo = mid
        else:
            hi = mid
    return (lo + hi) / 2


def _ibeta(a, b, x):
    if x <= 0:
        return 0.0
    if x >= 1:
        return 1.0
    front = exp(lgamma(a + b) - lgamma(a) - lgamma(b) + a * log(x) + b * log(1 - x))
    if x < (a + 1) / (a + b + 2):
        return front * _cf(a, b, x) / a
    return 1 - front * _cf(b, a, 1 - x) / b


def _cf(a, b, x):
    """Continued fraction for the incomplete beta function (Numerical Recipes, betacf)."""
    tiny = 1e-300
    c, d = 1.0, 1 - (a + b) * x / (a + 1)
    d = 1 / (d if abs(d) > tiny else tiny)
    h = d
    for m in range(1, 300):
        for num in (m * (b - m) * x / ((a + 2 * m - 1) * (a + 2 * m)),
                    -(a + m) * (a + b + m) * x / ((a + 2 * m) * (a + 2 * m + 1))):
            d = 1 + num * d
            d = 1 / (d if abs(d) > tiny else tiny)
            c = 1 + num / c
            c = c if abs(c) > tiny else tiny
            h *= d * c
        if abs(d * c - 1) < 1e-12:
            break
    return h


def default_rates(runs):
    """Where no model has measured a situation: a fresh whole attempt of the same task. Continuing from a
    shared state can only agree with the stored run more often, so these rates are an upper bound."""
    by_task = {}
    for r in runs:
        by_task.setdefault(r["task"], []).append(bool(r["passed"]))
    rate = {t: sum(v) / len(v) for t, v in by_task.items()}
    passes = [1 - rate[r["task"]] for r in runs if r["passed"]]
    fails = [rate[r["task"]] for r in runs if not r["passed"]]
    return (sum(passes) / len(passes) if passes else 0.5, sum(fails) / len(fails) if fails else 0.5)


def prior(runs, situations):
    """Beta parameters per situation before this model's own paired continuations."""
    lose0, gain0 = default_rates(runs)
    out = {}
    for s in situations:
        if s in LUNA and LUNA[s][0]:
            passes, lost, fails, won = LUNA[s]
            lose = lost / passes
            gain = won / fails if fails else gain0
            source = "luna"
        else:
            lose, gain, source = lose0, gain0, "whole-attempt rate"
        out[s] = dict(lose=[JEFFREYS + WEIGHT * lose, JEFFREYS + WEIGHT * (1 - lose)],
                      gain=[JEFFREYS + WEIGHT * gain, JEFFREYS + WEIGHT * (1 - gain)], source=source)
    return out


class Calibration:
    """Per-model posteriors kept in one JSON file, with every observation that moved them, so that a
    later decision can be re-made from the same counts and the same observation is never counted twice."""

    def __init__(self, path):
        self.path = Path(path)
        self.data = json.loads(self.path.read_text()) if self.path.is_file() else dict(models={})

    def save(self):
        tmp = self.path.with_suffix(".tmp")
        tmp.write_text(json.dumps(self.data, indent=1, sort_keys=True) + "\n")
        tmp.replace(self.path)

    def model(self, name, runs=None):
        m = self.data["models"].setdefault(name, dict(situations={}, observations={}))
        if runs is not None:
            situations = sorted({s for r in runs for s in r["after"]} | {"start"})
            for s, p in prior(runs, situations).items():
                m["situations"].setdefault(s, dict(prior=p, lose=[0, 0], gain=[0, 0]))
        return m

    def posterior(self, name, situation, runs=None):
        m = self.model(name, runs)
        if situation not in m["situations"]:
            lose0, gain0 = default_rates(runs or [])
            m["situations"][situation] = dict(prior=dict(
                lose=[JEFFREYS + WEIGHT * lose0, JEFFREYS + WEIGHT * (1 - lose0)],
                gain=[JEFFREYS + WEIGHT * gain0, JEFFREYS + WEIGHT * (1 - gain0)], source="whole-attempt rate"),
                lose=[0, 0], gain=[0, 0])
        s = m["situations"][situation]
        return dict(lose=(s["prior"]["lose"][0] + s["lose"][0], s["prior"]["lose"][1] + s["lose"][1]),
                    gain=(s["prior"]["gain"][0] + s["gain"][0], s["prior"]["gain"][1] + s["gain"][1]))

    def observe(self, name, ident, situation, stored_pass, now_pass, runs=None):
        """One paired parent continuation: the parent, continued again from the state the stored run was
        in, passed or not. Returns False when this observation was already counted."""
        m = self.model(name, runs)
        if ident in m["observations"]:
            return False
        self.posterior(name, situation, runs)
        s = m["situations"][situation]
        if stored_pass:
            s["lose"][0 if not now_pass else 1] += 1
        else:
            s["gain"][0 if now_pass else 1] += 1
        m["observations"][ident] = dict(situation=situation, stored_pass=bool(stored_pass), now_pass=bool(now_pass))
        return True

    def width(self, name, situation, runs=None, stored_pass=None):
        """Width of the 90% interval of the rate a run with this stored grade measures (both when None)."""
        p = self.posterior(name, situation, runs)
        which = ("lose", "gain") if stored_pass is None else ("lose",) if stored_pass else ("gain",)
        return max(beta_quantile(*p[k], 0.95) - beta_quantile(*p[k], 0.05) for k in which)

    def pair_chance(self, name, situation, runs=None, stored_pass=None):
        """q: a reached run is always paired while the rate it measures has a 90% interval wider than NARROW,
        then less often as it narrows, never below FLOOR."""
        w = self.width(name, situation, runs, stored_pass)
        return 1.0 if w >= NARROW else max(FLOOR, w / NARROW)


def null_counts(reached, post, draws, rng):
    """Posterior predictive of a candidate with no effect: each reached run is a fresh parent continuation.
    `reached` holds (situation, stored_pass, area, protected) per reached run continued once; a run the
    parent passed and that was continued c times appears c times. Rates are drawn once per draw and shared
    by every run in that situation, so their uncertainty widens the spread as it should."""
    out = []
    for _ in range(draws):
        rates = {s: (rng.betavariate(*p["lose"]), rng.betavariate(*p["gain"])) for s, p in post.items()}
        wins = losses = protected = 0
        areas = {}
        for situation, stored_pass, area, guarded in reached:
            lose, gain = rates[situation]
            a = areas.setdefault(area, 0)
            if stored_pass:
                lost = rng.random() < lose
                losses += lost
                protected += lost and guarded
                areas[area] = a + lost
            else:
                won = rng.random() < gain
                wins += won
                areas[area] = a - won
        out.append((wins - losses, protected, areas))
    return out


def allowances(reached, post, alpha=0.05, draws=4000, seed=20261219):
    """What a candidate with no effect does by chance, from the posterior:

    gain_p(net)  chance of a net gain at least this large
    area         a net loss in one area this large or larger is held (at most alpha per area, Bonferroni)
    protected    losses in always-passed families above this are held (at most alpha)
    """
    rng = random.Random(seed)
    sims = null_counts(reached, post, draws, rng)
    nets = sorted(n for n, _, _ in sims)
    areas = sorted({a for _, _, x in sims for a in x})
    per_area = alpha / max(1, len(areas))
    area_allow = {}
    for a in areas:
        losses = sorted(x.get(a, 0) for _, _, x in sims)
        k = 1
        while sum(v >= k for v in losses) / draws > per_area:
            k += 1
        area_allow[a] = k
    prot = sorted(p for _, p, _ in sims)
    allowed = 0
    while sum(v > allowed for v in prot) / draws > alpha:
        allowed += 1

    def gain_p(net):
        return (sum(v >= net for v in nets) + 1) / (draws + 1)

    return gain_p, area_allow, allowed


def e_sign(wins, losses):
    """One-sided e-value for 'changes go the candidate's way more often than not': the likelihood ratio of a
    uniform mixture over p in [1/2, 1] against p = 1/2. Valid under any stopping rule (Ville's inequality),
    so it can be checked after every settled run."""
    n = wins + losses
    if n == 0:
        return 1.0
    # 2 * integral_{1/2}^{1} p^w (1-p)^l dp, by the regularized incomplete beta function.
    whole = exp(lgamma(wins + 1) + lgamma(losses + 1) - lgamma(n + 2))
    upper = 1 - _ibeta(wins + 1, losses + 1, 0.5)
    return 2 * whole * upper * 2 ** n


def settled_hold(wins, losses, failures_left, need, area_net, area_failures_left, area_allow, protected, protected_allow):
    """True when no outcome of the runs still to come can turn a hold into an advance: exact curtailment.
    Passes still to come can only add losses, so they never rescue a hold."""
    if wins + failures_left - losses < need:
        return "the needed net gain is out of reach"
    if protected > protected_allow:
        return "a family the parent always passed has lost too many runs"
    for area, net in area_net.items():
        if net - area_failures_left.get(area, 0) >= area_allow.get(area, 2):
            return f"area {area} has lost too many runs"
    return None


def settled_advance(wins, losses, passes_left, need, alpha, sign_p, area_net, area_allow, protected, protected_allow):
    """True when every reached stored pass has settled and the rule already advances. Runs still to come are
    stored failures, which can only add wins, so no outcome of them can turn the advance into a hold: exact
    curtailment, with no error cost. This replaces the e-value early accept, which with stored failures
    continued first fired after wins alone, before any pass that could lose had run."""
    if passes_left or wins - losses < need or sign_p(wins, losses) > alpha:
        return False
    if protected > protected_allow:
        return False
    return all(net < area_allow.get(a, 2) for a, net in area_net.items())


def hyper_upper(population, sample, seen, alpha):
    """Exact one-sided upper bound on how many of `population` stored passes the candidate breaks, when
    `seen` of a simple random sample of `sample` drawn without replacement broke: the largest count K for
    which seeing `seen` or fewer is still more likely than alpha (hypergeometric). With the whole population
    run it is `seen` itself."""
    if sample >= population:
        return seen
    total = comb(population, sample)
    bound = seen
    for k in range(seen, population - (sample - seen) + 1):
        p = sum(comb(k, x) * comb(population - k, sample - x) for x in range(seen + 1)) / total
        if p <= alpha:
            break
        bound = k
    return bound


def sample_size(wins, losses, population, need, alpha_bound, test, slack=0):
    """Fewest stored passes of the pool to run so that, if at most `slack` of them break, the bound still
    advances: wins less every loss the bound allows reach `need`, and `test(wins, losses)` holds at the bound.
    None when even running the whole pool with no break cannot advance (then the hold is exact). When no
    sample survives `slack` breaks, the plan falls back to surviving none, so slack never causes a hold."""
    for allowed in ((slack, 0) if slack else (0,)):
        for n in range(population + 1):
            seen = min(allowed, n)
            bound = hyper_upper(population, n, seen, alpha_bound)
            if wins - losses - bound >= need and test(wins, losses + bound):
                return n
    return None


def order(rows, runs, stable, rng):
    """Reached runs most able to decide first: the parent's stored failures (each a possible win) and stored
    passes in families it always passed (each a possible protected loss), then the rest, shuffled within."""
    def rank(row):
        b = runs[row["key"]]
        return 0 if not b["passed"] else 1 if stable.get(b["task"]) else 2
    rows = rows[:]
    rng.shuffle(rows)
    return sorted(rows, key=rank)
