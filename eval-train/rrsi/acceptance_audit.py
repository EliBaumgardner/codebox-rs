"""Zero-call checks for attainable power, equal-size controls and early rejection."""

from math import comb
from pathlib import Path
from . import acceptance as policy, acceptance_runner as runner, acceptance_study as study
from .validation_receipts import AREAS


def power_ceiling(n, alpha, noise=45 / 135):
    """Most powerful randomized test for the two specified four-cell multinomials."""

    def rates(delta):
        win, loss = (noise + delta) / 2, (noise - delta) / 2
        return win, loss, study.BASE - loss, 1 - study.BASE - win

    null, gain = rates(0), rates(0.05)
    ranked = []
    for w in range(n + 1):
        for lost in range(n - w + 1):
            for both in range(n - w - lost + 1):
                counts = (w, lost, both, n - w - lost - both)
                count = comb(n, w) * comb(n - w, lost) * comb(n - w - lost, both)
                p = q = count
                for k, a, b in zip(counts, null, gain):
                    p *= a**k
                    q *= b**k
                ranked.append((q / p, p, q))
    power = 0.0
    for ratio, p, q in sorted(ranked, reverse=True):
        if alpha <= p:
            return power + alpha * ratio
        alpha -= p
        power += q
    raise ValueError("invalid probability")


def saving(n, case, draws, seed):
    """Identical outcomes go to both rules. Shadow cost counts families through first area veto."""
    import numpy as np

    rng = np.random.default_rng(seed)
    old = np.full((draws, 6), study.BASE)
    delta = study.opportunity(rng, case, 0, draws)
    new = old + delta
    s, t, _ = study.outcomes(rng, old, new, policy.SCREEN, 45 / 135)
    screened = (s - t).sum(1) >= 0
    w, lost, both = study.outcomes(rng, old, new, n, 45 / 135)
    root = w + both - rng.binomial(n, old)
    passed = policy.decide(
        w,
        lost,
        root,
        (both + lost).sum(1),
        1,
        1,
        n=n,
        horizon=3,
        round_index=0,
        screened=screened,
        complete=True,
        spend=3,
        ceiling=3,
    )
    # Old fixed screen at the same confirmation size, neutral costs and no protected fault.
    full = 6 * n
    net = (w - lost).sum(1)
    legacy = (
        (net >= max(1, round(0.02 * full)))
        & ((lost - w).max(1) < 2)
        & (w.sum(1) >= policy.critical(full, 0.05 / 6)[(w + lost).sum(1)])
    )
    ok = (w >= policy.critical(n, policy.allocation(3, 0))[w + lost]) & (root >= 0)
    order = np.argsort(s - t, axis=1, kind="stable")
    ordered = np.take_along_axis(ok, order, axis=1)
    blocks = np.where(ordered.all(1), 6, 1 + np.argmax(~ordered, axis=1))
    if np.any(passed & ((blocks < 6) | ~screened)):
        raise ValueError("lost a passing assignment")
    pilot = 6 * policy.SCREEN + policy.PROTECTED
    fixed = pilot + screened * full
    stopped = pilot + screened * blocks * n
    return dict(
        case=case,
        starts=draws,
        per_area=n,
        full_mean_families=float(fixed.mean()),
        stopped_mean_families=float(stopped.mean()),
        saving=float(1 - stopped.sum() / fixed.sum()),
        original_at_equal_confirmation=int(legacy.sum()),
        new_policy=int(passed.sum()),
    )


def exercise(n, proof):
    """Send full normalized synthetic receipts through the controller, including cut-short controls."""
    from . import controller

    cases = []
    for phase, size in (
        ("screen", policy.SCREEN),
        ("confirmation", n),
        ("protected", policy.PROTECTED // 6),
    ):
        for area in AREAS:
            for i in range(size):
                cases.append(
                    dict(
                        family=f"{phase}.{area}.{i}",
                        phase=phase,
                        area=area,
                        state="fresh",
                        exposed=False,
                        regression_only=False,
                        lineage=[],
                    )
                )
    identities = {
        k: "fixture-" + k
        for k in (
            "root",
            "child",
            "parent",
            "worker",
            "provider",
            "observer",
            "scorer",
            "policy",
            "operator",
            "source",
        )
    }
    lock = runner.prepare(n, 3, 0, cases, identities, 0, 1, 3 * len(cases), proof)

    def build(r, case):
        i = int(r["family"].split(".")[-1])
        parent = i % 20 < 14 or r["phase"] == "protected"
        child = parent or i % 20 == 14
        if case == "loss" and r["area"] == "api" and r["phase"] != "protected":
            child = parent and i % 20 != 0
        if case == "protected" and r["phase"] == "protected":
            child = False

        def arm(side, passed):
            return dict(
                attempt=r["family"] + side,
                tokens=1,
                verified=passed,
                complete=True,
                state=r["state"],
            )

        return dict(
            r,
            parent=arm("parent", parent),
            root=arm("root", parent),
            child=arm("child", child),
            identities=identities,
        )

    evidence = {}
    for case in ("gain", "loss", "protected"):
        rows = [build(r, case) for r in lock["schedule"]]
        full = controller.confirm_delivery(lock, lock["sha256"], rows)
        abbreviated = runner.replay(lock, lock["sha256"], lambda r: build(r, case))
        expected = "nominate" if case == "gain" else "hold"
        if not full["decision"] == abbreviated["decision"] == expected:
            raise ValueError("decision disagreement")
        evidence[case] = dict(full=full, stopped=abbreviated)
    return evidence


def audit(folder, proof):
    from . import objectives

    n = runner.validated(folder, proof)
    return dict(
        frozen=proof,
        code=objectives.digest(Path(__file__)),
        ceiling_on_48=power_ceiling(48, 0.05),
        comparisons=[
            saving(size, c, 10000, 194161 + study.SCENARIOS.index(c))
            for size in (8, n)
            for c in ("target", "null", "hidden", "cumulative")
        ],
        normalized_controls=exercise(n, proof),
        live=False,
    )


if __name__ == "__main__":
    import argparse
    from .objectives import save

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("proof")
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    save(args.out, audit(args.folder, args.proof))
