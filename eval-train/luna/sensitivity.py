"""Conditional planning scenarios only. Never produce search or promotion evidence."""

from math import isfinite
from random import Random
from statistics import mean
import simulate_evaluation as sim


def _shift(p, delta):
    return min(1.0, max(0.0, p + delta))


def forecast(
    report, *, seed, worlds=2000, repeats=3, invalid=0.0, protected=1.0, proposals=1, drift=0.0
):
    if not report["complete"]:
        raise ValueError("need complete audited development evidence")
    if (
        not 1 <= worlds <= 100000
        or not 3 <= repeats <= 50
        or not 1 <= proposals <= 100
        or any(not isfinite(x) or not 0 <= x <= 1 for x in (invalid, protected, drift))
    ):
        raise ValueError("invalid scenario")
    entries = list(report["families"].values())
    n = len(entries)
    plan = sim.panel(n, repeats, 0.05)
    # The current eligibility rule on equal costs still checks losses and retention.
    plan.update(objective="quality", token_cap=200000)
    rng = Random(seed)
    baseline = [(round(r["codebox"] * 6) + 0.5) / 7 for r in entries]
    results = []
    for area, gain in [(None, g) for g in (-0.05, 0, 0.02, 0.05, 0.1, 0.15, 0.2)] + [
        (a, 0.2) for a in sorted({r["area"] for r in entries})
    ]:
        after = [
            _shift(p, gain) if area is None or row["area"] == area else p
            for p, row in zip(baseline, entries)
        ]
        effect = mean(
            _shift(q, bump) - _shift(p, bump)
            for p, q in zip(baseline, after)
            for bump in (-drift, drift)
        )
        hit = eligible = incomplete = losses = protected_signals = 0
        for _ in range(worlds):
            any_hit = any_screen = any_loss = any_protected = False
            broken = False
            for _ in range(proposals):
                if invalid and rng.random() < 1 - (1 - invalid) ** (3 * repeats * (n + 1)):
                    broken = True
                    break
                bump = rng.choice((-drift, drift))
                triples = [
                    sim.draw(rng, repeats, _shift(p, bump), _shift(q, bump), 0)
                    for p, q in zip(baseline, after)
                ]
                anchor = sim.draw(rng, repeats, 1, protected, 0)
                diffs = [b - a for a, _, b in triples]
                signal = sim.detects(diffs, 0.05)
                any_hit |= signal
                any_loss |= min(diffs) < 0
                any_protected |= signal and anchor == (repeats,) * 3
                # Both earlier conditions veto by construction in calibration.assess.
                if min(diffs) >= 0 and anchor == (repeats,) * 3:
                    any_screen |= not sim.screen(plan, triples + [anchor])
            if broken:
                incomplete += 1
                continue
            hit += any_hit
            eligible += any_screen
            losses += any_loss
            protected_signals += any_protected
        results.append(
            dict(
                area=area,
                requested=gain,
                expected_after_clipping=effect,
                paired=sim.interval(hit, worlds),
                current_screen=sim.interval(eligible, worlds),
                paired_with_anchor=sim.interval(protected_signals, worlds),
                any_observed_loss=sim.interval(losses, worlds),
                incomplete=sim.interval(incomplete, worlds),
            )
        )
    null = next(s for s in results if s["requested"] == 0)
    resolution = {}
    for test in ("paired", "current_screen", "paired_with_anchor"):
        eligible_gains = [
            s["expected_after_clipping"]
            for s in results
            if s["area"] is None
            and s["requested"] > 0
            and s[test]["mc95"][0] >= 0.80
            and null[test]["mc95"][1] <= 0.05
        ]
        resolution[test] = min(eligible_gains, default=None)
    return dict(
        planning_only=True,
        minimum_tested_gain_at_80_power_5_false_alarm=resolution,
        seed=seed,
        worlds=worlds,
        repeats=repeats,
        proposals=proposals,
        invalid=invalid,
        protected=protected,
        drift=drift,
        scenarios=results,
        assumptions=[
            "Fixed families, probabilities smoothed by half a success and half a failure per family.",
            "Independent draws given common drift per proposal. Repeated proposals count any signal across comparisons.",
            "One synthetic protected task. Equal tokens. A missing record invalidates the whole study.",
            "Intervals cover Monte Carlo error only. No empirical intervention effect, cost or search guarantee.",
        ],
    )
