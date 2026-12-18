"""Offline sensitivity diagnostics. No CLI calls, edits, or promotion logic."""

import argparse
import math
import random
from collections import defaultdict
from pathlib import Path
from eval_suite import campaign as c
from efficiency import audit
from luna import report
from luna_inventory import eligible


def combine(sample):
    # Each entry holds two complete family totals: cost, passes, attempts.
    left, right = zip(*sample)
    (a, b, n), (x, y, m) = [tuple(map(sum, zip(*v))) for v in (left, right)]
    return (x * b / (a * y) if a and b and y else None), y / m - b / n


def limits(obs, alpha):
    # An undefined ratio consumes tail mass, never discard an unidentifiable draw.
    vals = sorted(v for v in obs if v is not None)
    lost = len(obs) - len(vals)
    rank = math.floor(len(obs) * alpha)
    return dict(
        unknown=lost,
        lo=vals[rank - lost] if rank >= lost else None,
        hi=vals[len(obs) - rank - 1] if rank >= lost else None,
    )


def resample(pairs, n, seed, *, flip=False, draws=5000):
    rng = random.Random(seed)
    samples = []
    for _ in range(draws):
        picked = rng.choices(pairs, k=n)
        if flip:
            picked = [p[::-1] if rng.getrandbits(1) else p for p in picked]
        samples.append(combine(picked))
    cost, quality = zip(*samples)
    return dict(cost_ratio=limits(cost, 0.025), accuracy_delta=limits(quality, 0.025))


def archive(source):
    ledger = c.read(source / "ledger.json")
    plan = c.read(source / "cli-plan.json")
    excluded, _, rows = eligible(plan, ledger)
    family = defaultdict(lambda: defaultdict(list))
    seen = set()
    for r in rows:
        if r["arm"] not in ("A", "A2"):
            continue
        path = source / "trials" / r["key"]
        if report.evidence_hash(path) != c.read(path / "receipt.json"):
            raise ValueError("bad receipt")
        raw = c.read(path / "result.json")
        if any(raw[k] != r[k] for k in ("status", "tokens", "passed", "key")):
            raise ValueError("ledger drift")
        stats = audit.measure(path, "luna", r, seen)
        family[r["task"]][r["arm"]].append(
            (r["block"], stats["credits"], int(r["passed"]), r["tokens"])
        )
    if not all(
        sorted(x[0] for x in f[a]) == [0, 1, 2]
        for f in family.values()
        for a in ("A", "A2")
    ):
        raise ValueError("missing repeat")
    estimates = {}
    for reps in (1, 3):
        pairs = []
        for f in family.values():
            arms = []
            for a in ("A", "A2"):
                g = sorted(f[a])[:reps]
                arms.append((sum(x[1] for x in g), sum(x[2] for x in g), reps))
            pairs.append(tuple(arms))
        for n in (6, 48, 96):
            stats = resample(pairs, n, 20261216 + reps + n, flip=True)
            # These are illustrative alternative data-generating assumptions, not acceptance margins.
            high = stats["cost_ratio"]["hi"]
            stats["if_cost_decreases_10pct_upper"] = (
                None if high is None else high * 0.9
            )
            stats["if_accuracy_falls_10points_upper"] = (
                stats["accuracy_delta"]["hi"] - 0.10
            )
            over = sum(
                any(x[3] > 200000 for g in f.values() for x in sorted(g)[:reps])
                for f in family.values()
            )
            stats["empirical_any_reference_crossing"] = (
                1 - (1 - over / len(family)) ** n
            )
            estimates[f"{n} families x {reps} repeats"] = stats
    return dict(
        source=c.fingerprint(ledger),
        families=len(family),
        excluded=excluded,
        draws=5000,
        scenarios=estimates,
        interpretation="Historical pair resampling with random orientation. No model transfer assumed. A cost reduction scales each cost ratio. A ten point loss shifts the difference distribution. No decision threshold is inferred.",
    )


def pilot(summary, track):
    if summary["state"] != "complete":
        return dict(status="incomplete")
    groups = defaultdict(dict)
    for r in summary["rows"]:
        if r["task"] == "probe":
            continue
        groups[r["task"]][r["arm"]] = (
            r["credits"] if track == "luna" else r["tokens"],
            int(r["passed"]),
            1,
        )
    results = {}
    for a in summary["decisions"]:
        pairs = [(f["control"], f[a]) for f in groups.values()]
        results[a] = dict(
            observed=combine(pairs), descriptive=resample(pairs, len(pairs), 20261216)
        )
    return dict(
        families=len(groups),
        results=results,
        interpretation="Descriptive 95 percent family bootstrap. One draw per arm, no confirmation decision.",
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("source", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--track", choices=["luna", "local"])
    a = p.parse_args()
    c.write(a.out, pilot(c.read(a.source), a.track) if a.track else archive(a.source))
