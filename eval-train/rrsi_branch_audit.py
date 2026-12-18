"""Read-only decomposition on the original matched seeds, without changing choices."""

from collections import Counter
from pathlib import Path
from rrsi import branches as b, luna_branches as sim
from promotion.common import fingerprint, read, write, digest


class Audit(sim.World):
    def measure(self, stage, i, names):
        ids, data = super().measure(stage, i, names)
        if stage == "validation":
            old = data[b.ROOT]
            margins = [
                (b.delta(old, new), new.tokens <= old.tokens)
                for name, new in data.items()
                if name != b.ROOT
            ]
            self.stats["opened"] += 1
            self.stats["positive"] += any(sum(d) > 0 for d, _ in margins)
            self.stats["positive_cost_ok"] += any(
                sum(d) > 0 and cost for d, cost in margins
            )
            self.stats["no_loss_positive"] += any(
                sum(d) > 0 and min(d) >= 0 for d, _ in margins
            )
            self.stats["passed_all"] += any(
                sum(d) > 0 and min(d) >= 0 and cost for d, cost in margins
            )
        return ids, data


def analyze(pool, results):
    summary = {}
    for name, row in results.items():
        if not name.endswith(("/five", "/five_equal_spend", "/enabling")):
            continue
        generator, case = name.split("/")
        counts = Counter()
        for seed in range(row["first_seed"], row["first_seed"] + row["n"]):
            world = Audit(pool, case, seed, generator)
            world.stats = counts
            r = b.tournament(world, "branch_recursive", world.calibrate())
            counts["nomination"] += r["nomination"]
        expected = row["lanes"]["branch_recursive"]
        if (
            counts["passed_all"] != expected["finalist"]
            or counts["opened"] != expected["rechecked"]
            or counts["nomination"] != expected["detected"]
        ):
            raise ValueError("selection mismatch")
        summary[name] = dict(counts)
    return summary


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser(description=__doc__)
    for field in ("input", "inventory", "comparison", "out"):
        parser.add_argument(field, type=Path)
    args = parser.parse_args()
    pool, checks = sim.archived(args.input, args.inventory)
    data = read(args.comparison / "results.json")
    manifest = read(args.comparison / "manifest.json")
    if checks != manifest["model"] or data["manifest"] != fingerprint(manifest):
        raise ValueError("changed inputs")
    write(
        args.out,
        dict(
            parent=digest(args.comparison / "results.json"),
            diagnostic=True,
            validation=analyze(pool, data["results"]),
        ),
    )
