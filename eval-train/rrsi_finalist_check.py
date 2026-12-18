"""Post-study diagnostic for one known, locked five-point improvement.

Uses new synthetic development seeds. Does not reselect, qualify, or access
live or private data. Counts every opportunity with the cost rule intact.
"""

from pathlib import Path
from collections import Counter
from paired import rule
from promotion.common import write, digest
from rrsi import branches as b, luna_branches as sim


def isolated(pool, generator, n):
    counts = Counter()
    for i in range(n):
        world = sim.World(pool, "five", 93400200 + i, generator)
        world.effect["c0_0"] = world.real["c0_0"] = 0.05
        world.freeze("c0_0")
        _, scores = world.measure("confirmation", 3, (b.ROOT, "c0_0"))
        base, child = scores[b.ROOT], scores["c0_0"]
        for row in (base, child):
            row.validate(300, 0)
        d = b.delta(base, child)
        signal = rule.screen(d, b.K, 0.05, True, proposals=1) == "gain"
        counts["gain"] += signal
        counts["within_cost"] += child.tokens <= base.tokens
        counts["both"] += signal and child.tokens <= base.tokens
        counts["net_passes"] += sum(d)
    return dict(counts, n=n, first_seed=93400200)


if __name__ == "__main__":
    import sys

    protocol, inventory, out = map(Path, sys.argv[1:])
    pool, audit = sim.archived(protocol, inventory)
    write(
        out,
        dict(
            post_study=True,
            digest=digest(Path(__file__)),
            evidence=audit["records"],
            estimates={g: isolated(pool, g, 2000) for g in ("triples", "draws")},
        ),
    )
