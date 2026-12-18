"""Post-pilot development sensitivity. No inference authority or qualification."""

from argparse import ArgumentParser
from pathlib import Path
from random import Random
from statistics import NormalDist, mean
from promotion.common import write
from rrsi import qualification, selectors, simulation
from rrsi.selection import common_holds

SEED = 377020000
SIZES = (12, 48, 144, 480, 720)


def diagnostic(pool, runs):
    base = mean(sum(a) + sum(b) for a, b in pool) / 6
    var = mean(((sum(a) - sum(b)) / 3) ** 2 for a, b in pool)
    z = NormalDist().inv_cdf
    estimate = var * ((z(1 - 0.05 / 12) + z(0.8)) / 0.05) ** 2
    curves = {}
    for scenario in ("target", "alternative"):
        rates = {n: [0, 0] for n in SIZES}
        if scenario == "alternative":
            base = mean((sum(a) + sum(b) + 0.5) / 7 for a, b in pool)
        for i in range(runs):
            key = SEED + 10 * i
            pairs = simulation.draw(
                Random(key), pool, max(SIZES), 0, 0.05, scenario, base, Random(key + 1)
            )
            common = simulation.draw(
                Random(key + 2), pool, 144, 0, 0.05, scenario, base, Random(key + 3)
            )
            controls = simulation.draw(
                Random(key + 4), pool, 144, 0, 0, scenario, base, Random(key + 3)
            )
            for n in SIZES:
                d = min(n - 1, 144)
                scores = dict(
                    child=mean(y for x, y in common[:d]) / 3,
                    parent=mean(x for x, y in common[:d]) / 3,
                    baseline=mean(x for x, y in controls[:d]) / 3,
                    best=mean(y for x, y in controls[:d]) / 3,
                )
                flags = dict.fromkeys(scores, False)
                holds = common_holds(scores, base, 0.096, flags, flags, False)
                signal, _ = selectors.assess("paired", pairs[:n], 3, 0.05, 12, n)
                rates[n][0] += signal == "gain"
                rates[n][1] += signal == "gain" and not holds
        curves[scenario] = [
            dict(
                fresh=n,
                common=min(n - 1, 144),
                selector_only=alone / runs,
                after_common=full / runs,
                bounds=simulation.interval(full / runs, runs),
                solver_maximum=4 * 3 * 3 * (4 * (min(n - 1, 144) + 1) + 2 * n),
            )
            for n, (alone, full) in rates.items()
        ]
    return dict(
        seed=SEED,
        runs=runs,
        conditional_null_variance=var,
        normal_approximation=estimate,
        curves=curves,
        scope="Development only. First recursive proposal, stable anchors, equal spend, no repetitions of search.",
    )


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("protocol", type=Path)
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    history, _ = qualification.archived(qualification.read(args.protocol)["inputs"])
    result = diagnostic(simulation.population(history), 1000)
    write(args.out, result)
    print(result)
