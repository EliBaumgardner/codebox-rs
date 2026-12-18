"""Known increments on exposed C++ outcomes. No search or qualification authority."""

from collections import Counter
from random import Random
from pathlib import Path
from math import ceil

from promotion.common import digest, fingerprint, write

from paired import rule
from simulate_evaluation import interval
from . import selection, scope_replay


def contrast(delta, decisions):
    return dict(
        extra=sum(delta),
        affected=sum(bool(x) for x in delta),
        p=rule.tail(delta),
        signal=rule.screen(delta, 3, 0.05, True, proposals=decisions),
    )


def clone(capacity, size, packed):
    # One count per family. Packing maximizes within-family dependence.
    delta = []
    left = abs(size)
    for available in sorted(capacity, reverse=True):
        change = min(left, available if packed else int(available > 0))
        left -= change
        delta.append(change if size >= 0 else -change)
    if left:
        return dict(infeasible=True)
    return {str(n): contrast(delta, n) for n in (6, 12)}


def families(audit):
    rows = audit["copies"]["rows"]
    names = sorted({r["task"] for r in rows})
    panel = [t for t in audit["tasks"] if t["id"] in names]
    selection.contrasts(rows, "A", "A2", panel, 3)
    if (
        len(panel) != 45
        or any(t["protected"] for t in panel)
        or any(r["over_reference"] or r["arm"] not in ("A", "A2") for r in rows)
    ):
        raise ValueError("expected unchanged development controls")
    witness = {r["task"] for r in rows + audit["adapter"]["rows"] if r["passed"]}
    pool = []
    for name in names:
        pair = []
        for arm in ("A", "A2"):
            block = [r for r in rows if r["task"] == name and r["arm"] == arm]
            passed = sum(r["passed"] for r in block)
            pair.append(
                (
                    passed,
                    sum(r["tokens"] for r in block),
                    3 - passed if name in witness else 0,
                )
            )
        pool.append(pair)
    return pool


def simulate(pool, seed, trials=10000):
    rng = Random(seed)
    scenarios = [(0, 6), (-7, 6), (7, 6), (7, 12), (14, 6)]
    tally = {case: Counter() for case in scenarios}
    for _ in range(trials):
        changes, fixes, harms = [], [], []
        cost = 0
        for i, pair in enumerate(pool):
            old, new = pair if rng.getrandbits(1) else pair[::-1]
            changes.append(new[0] - old[0])
            cost += new[1] - old[1]
            fixes.extend([i] * new[2])
            harms.extend([i] * new[0])
        rng.shuffle(fixes)
        rng.shuffle(harms)
        for size, decisions in scenarios:
            counts = tally[size, decisions]
            candidates = fixes if size >= 0 else harms
            if len(candidates) < abs(size):
                counts["infeasible"] += 1
                continue
            delta = changes.copy()
            for idx in candidates[: abs(size)]:
                delta[idx] += 1 if size > 0 else -1
            signal = rule.screen(delta, 3, 0.05, True, proposals=decisions)
            counts[signal] += 1
            if signal == "gain" and cost <= 0:
                counts["after_cost"] += 1
    return {
        f"{size}/{decisions}": {
            metric: interval(counts[metric], trials)
            for metric in ("gain", "after_cost", "harm", "infeasible")
        }
        for (size, decisions), counts in tally.items()
    }


def adapter(audit):
    rows = audit["adapter"]["rows"]
    tasks = audit["tasks"]
    selection.contrasts(rows, "old", "new", tasks, 3)
    result = {}
    for endpoint in ("functional", "status"):
        pairs = [
            dict(r, block=r["repeat"], status=r[endpoint], passed=r[endpoint] == "pass")
            for r in rows
        ]
        report = rule.assess(tasks, pairs, **audit["schedule"])
        key = "verified" if endpoint == "status" else "functional"
        result[key] = {
            k: report[k]
            for k in (
                "observed_passes",
                "p_gain",
                "holds",
                "tokens",
                "signal",
                "nominate",
            )
        }
        failed = {
            (s["task"], s["block"])
            for s in pairs
            if s["arm"] == "new" and not s["passed"]
        }
        result[key]["lost_passes"] = sum(
            r["arm"] == "old" and r["passed"] and (r["task"], r["block"]) in failed
            for r in pairs
        )
    return result


def replay(audit):
    observed = adapter(audit)
    pool = families(audit)
    controls = {}
    for j, arm in enumerate(("A", "A2")):
        base = [pair[j] for pair in pool]
        controls[arm] = dict(
            verified=sum(row[0] for row in base),
            eligible=sum(row[2] for row in base),
            unchanged=contrast([pair[1 - j][0] - pair[j][0] for pair in pool], 6),
            clone={
                f"{size}/{shape}": clone(
                    [r[2] if size >= 0 else r[0] for r in base], size, shape == "packed"
                )
                for size in (0, -7, 7, 14)
                for shape in ("spread", "packed")
            },
        )
    return dict(
        observed=observed,
        scoped=scope_replay.run(audit, pool),
        controls=controls,
        issues={key: audit[key]["issues"] for key in ("adapter", "copies")},
        downgraded={key: audit[key]["downgraded"] for key in ("adapter", "copies")},
        swaps={str(seed): simulate(pool, seed) for seed in (171201, 171202)},
    )


def resolution(blocks, repeats, alpha, decisions):
    """Optimistic minimum with no losses and wins spread over distinct families."""
    if not 0 < alpha <= 0.05 or decisions < 1 or repeats < 1:
        raise ValueError("invalid paired design")
    votes = 1
    while 2 ** (-votes) > alpha / decisions:
        votes += 1
    return dict(
        minimum_winning_families=votes,
        best_case_only=True,
        blocks=[
            dict(
                families=n,
                attempts=n * repeats,
                minimum_extra_passes=max(
                    votes, ceil(rule.PLANNING_GAIN * (n * repeats))
                )
                if votes <= n
                else None,
            )
            for n in blocks
        ],
    )


def run(protocol, inventory, out):
    from . import control_archive, control_paths, transport

    if out.exists():
        raise ValueError("fresh diagnostic output required")
    version = transport.version()
    guide = Path(__file__).parents[1] / "guide/positive-controls.md"
    design = digest(guide)
    stability_design = digest(guide.with_name("stability.md"))
    audit = control_archive.audit(protocol, inventory)
    result = dict(
        scope="offline",
        production=False,
        live_search=False,
        decision="retain",
        protocol=design,
        stability_protocol=stability_design,
        controller=version,
        audited=fingerprint(audit),
        inputs=audit["identity"]["inputs"],
        scores=replay(audit),
        scripted=control_paths.check(),
    )
    if (
        transport.version() != version
        or digest(guide) != design
        or digest(guide.with_name("stability.md")) != stability_design
    ):
        raise ValueError("changed diagnostic")
    write(out, result)
    return dict(
        decision="retain",
        production=False,
        live_search=False,
        report=fingerprint(result),
        adapter=result["scores"]["observed"],
    )
