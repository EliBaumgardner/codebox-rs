"""Offline audit of frozen evidence plus independent-seed size and power checks."""

import argparse
from collections import Counter
from pathlib import Path
from random import Random
from statistics import mean
from eval_suite import campaign
from simulate_evaluation import interval
from .rule import STANDARD, PRECISE, assess, screen, validate


def replay(history):
    families = history["scored"]["families"]
    tasks = [dict(id=name, family=name, area=r["area"]) for name, r in families.items()]
    outputs = {}
    for first, second in (("A", "A2"), ("A2", "A")):
        rows = []
        for name, item in families.items():
            for arm, src in (("old", first), ("new", second)):
                for i, status in enumerate(item["outcomes"][src]):
                    rows.append(
                        dict(
                            task=name,
                            arm=arm,
                            block=i,
                            status=status,
                            passed=status == "pass",
                            tokens=1,
                        )
                    )
        outputs[first] = assess(tasks, rows)
    return dict(observations=outputs, cost="unit cost for the score replay only")


def simulate(prob, delta, looks, seed, n, *, proposals=1, targeted=False, common=0.0, drift=0.0):
    validate(looks)
    rng = Random(seed)
    events = Counter()
    repeats = 0
    for _ in range(n):
        outcomes = set()
        for _ in range(proposals):
            running = [0] * len(prob)
            previous = 0
            for stage, (k, a) in enumerate(looks):
                size = k - previous
                previous = k
                move = rng.choice((-drift, drift)) if drift else 0.0
                for j, p in enumerate(prob):
                    old = max(0.0, min(1.0, p + move))
                    new = max(
                        0.0, min(1.0, p + move + (delta if not targeted or j % 4 == 0 else 0))
                    )
                    if common:
                        for _ in range(size):
                            v = rng.random()
                            running[j] += int(v < new) - int(
                                (v if rng.random() < common else rng.random()) < old
                            )
                    else:
                        running[j] += rng.binomialvariate(size, new) - rng.binomialvariate(
                            size, old
                        )
                result = screen(running, k, a, stage == len(looks) - 1, proposals=proposals)
                if result != "continue":
                    break
            repeats += k
            outcomes.add(result)
        events.update(outcomes)
    return dict(
        request=delta,
        actual=mean(
            min(1, max(0, p + delta)) - p if not targeted or j % 4 == 0 else 0
            for j, p in enumerate(prob)
        ),
        gain=interval(events["gain"], n),
        harm=interval(events["harm"], n),
        events=events,
        average_repeats=repeats / n / proposals,
        common=common,
        drift=drift,
        proposals=proposals,
        targeted=targeted,
    )


def validate_design(history, out, n=2000):
    out.mkdir(mode=0o700)
    prior = replay(history)
    campaign.write(out / "replay.json", prior)
    prob = [
        (round(v["codebox"] * 6) + 0.5) / 7
        for _, v in sorted(history["scored"]["families"].items())
    ]
    if len(prob) != 45:
        raise ValueError("unexpected baseline")
    checks = {}
    for label, looks in (("standard", STANDARD), ("precision", PRECISE)):
        for seed in (20261227, 20261228):
            tests = [
                (0, {}),
                (-0.05, {}),
                (0.02, {}),
                (0.05, {}),
                (0.10, {}),
                (0.15, {}),
                (0, dict(common=0.35, drift=0.04)),
                (0, dict(proposals=3)),
                (0.20, dict(targeted=True)),
            ]
            records = [
                simulate(prob, d, looks, seed + 101 * i, n, **options)
                for i, (d, options) in enumerate(tests)
            ]
            name = f"{label}-{seed}"
            campaign.write(
                out / (name + ".json"), dict(worlds=n, seed=seed, looks=looks, records=records)
            )
            checks[name] = dict(
                null=[r["gain"]["rate"] for r in records if r["request"] == 0],
                harm=records[1]["harm"]["rate"],
                gain=[(r["actual"], r["gain"]["rate"]) for r in records[2:6]],
                expected_null_pairs=records[0]["average_repeats"] * len(prob),
            )
            print(name, checks[name], flush=True)
    campaign.write(
        out / "validation.json",
        dict(
            assumptions="Fixed tasks. Independent trials given probabilities unless noted. Equal costs. Decision signal only. No promotion.",
            checks=checks,
        ),
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("history", type=Path)
    p.add_argument("out", type=Path)
    args = p.parse_args()
    validate_design(campaign.read(args.history), args.out)
