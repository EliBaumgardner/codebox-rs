"""Paired development and independent replication of a frozen delivery policy."""

from concurrent.futures import ProcessPoolExecutor


from . import acceptance as policy
from .objectives import seal, verify

SCENARIOS = (
    "target",
    "alternative",
    "null",
    "drift",
    "hidden",
    "cumulative",
    "protected",
    "intermittent",
    "mixed",
    "expensive",
    "missing",
    "cost_only",
    "overfit",
    "dormant",
    "sustained",
    "slow_loss",
)
CANDIDATES = (8, 512, 2048, 4096, 5120)
BASE = 34 / 48
PANEL = 48
LIMIT = 120  # maximum modeled units per assignment, as in decision 91
FINAL = 10000


def design():
    import numpy as np
    import scipy
    from .qualification import version

    return seal(
        dict(
            policy="area-confirmation-v1",
            version=version(),
            numpy=np.__version__,
            scipy=scipy.__version__,
            candidates=list(CANDIDATES),
            horizons=list(policy.HORIZONS),
            development=[12001, 12002],
            independent=[82513461, 162543771],
            scenarios=list(SCENARIOS),
            first_effect=0.05,
            family_error=0.05,
            minimum=0.02,
            reference=BASE,
            discordance=[45 / 135, 0.5],
            max_per_assignment=LIMIT,
            first_lower=0.8,
            unsafe_upper=0.05,
            development_starts=1024,
            final_starts=FINAL,
            protected=policy.PROTECTED,
            screen=policy.SCREEN,
            independent_replications=2,
            method="exact conditional sign in all six areas, two lanes",
            deployment=False,
        )
    )


def opportunity(rng, case, i, draws):
    import numpy as np

    shape = (draws, 1)
    effect = np.zeros(shape)
    if case in ("target", "alternative"):
        if i == 0:
            effect.fill(0.05)
    elif case in ("hidden", "cumulative"):
        decline = 0.05 if case == "hidden" else 0.02
        effect = np.full((draws, 6), (0.30 + decline) / 5)
        effect[np.arange(draws), rng.integers(6, size=draws)] = -decline
    elif case == "mixed":
        effect = rng.choice([-0.05, -0.02, 0.0, 0.0, 0.01, 0.02, 0.05, 0.10], size=shape)
    elif case == "slow_loss":
        effect.fill(-0.01)
    elif case in ("protected", "intermittent", "expensive", "sustained", "overfit"):
        effect.fill(0.05)
    return effect


def outcomes(rng, p, c, n, noise):
    """Exact joint binary draws from the two marginals and discordance, aggregated by area."""
    import numpy as np

    delta = c - p
    d = np.clip(noise, abs(delta), np.maximum(0.0, np.minimum(c + p, 2 - c - p)))
    discordant = rng.binomial(n, d)
    fraction = 0.5 + 0.5 * delta / np.maximum(d, 1e-12)
    wins = rng.binomial(discordant, np.clip(fraction, 0.0, 1.0))
    losses = discordant - wins
    both = rng.binomial(
        n - discordant, np.clip((p + c - d) / np.maximum(2 * (1 - d), 1e-12), 0.0, 1.0)
    )
    return wins, losses, both


def search(args):
    import numpy as np

    seed, draws, horizon, case, n = args
    rng = np.random.default_rng([seed, horizon, SCENARIOS.index(case)])
    # Each index is a whole independent search. Lanes share opportunities and ceilings.
    shape = (draws, 6)
    h0 = np.full(shape, BASE)
    parents = [h0.copy(), h0.copy()]
    unsafe = np.zeros(draws, bool)
    first = np.zeros(draws, bool)
    steps = np.zeros((2, draws), int)
    costs = np.zeros((2, draws), np.int64)
    attempts = np.zeros_like(costs)
    noise = 0.5 if case == "alternative" else 45 / 135
    initial = (policy.SCREEN * 6 + policy.PROTECTED) * 3
    capacity = initial + 18 * n
    for i in range(horizon):
        move = opportunity(rng, case, i, draws)
        # A shared shift in task difficulty is not a treatment effect.
        drift = (0.04 if i % 2 else -0.04) if case == "drift" else 0.0
        unit = rng.integers(70, 121, draws)
        for lane, parent in enumerate(parents):
            candidate = np.clip((h0 if lane else parent) + move, 0.0, 1.0)
            p, c = np.clip(parent + drift, 0.0, 1.0), np.clip(candidate + drift, 0.0, 1.0)
            screen_w, screen_l, _ = outcomes(rng, p, c, policy.SCREEN, noise)
            broken = (
                rng.binomial(policy.PROTECTED, 0.10, draws)
                if case == "intermittent"
                else int(case == "protected")
            )
            costs[lane] += initial * unit
            attempts[lane] += initial
            # Receipt-integrity failures, withdrawals and dormant changes cannot proceed.
            eligible = policy.screen(
                (screen_w - screen_l).sum(1),
                broken,
                case not in ("missing", "dormant"),
                initial * unit,
                initial * LIMIT,
            )
            ids = np.flatnonzero(eligible)
            if not len(ids):
                continue
            old = p[ids]
            new = old if case == "overfit" else c[ids]
            w, lost, both = outcomes(rng, old, new, n, noise)
            before = (lost + both).sum(1)
            root_score = rng.binomial(n, np.clip(h0[ids] + drift, 0, 1))
            root = w + both - root_score
            child_price = unit[ids] * (
                1.30 if case == "expensive" else 0.75 if case == "cost_only" else 1.0
            )
            parent_price = unit[ids] * 6 * n
            paid = 2 * parent_price + np.ceil(child_price * 6 * n).astype(np.int64)
            costs[lane, ids] += paid
            attempts[lane, ids] += 18 * n
            ok = policy.decide(
                w,
                lost,
                root,
                before,
                parent_price,
                paid - 2 * parent_price,
                n=n,
                horizon=horizon,
                round_index=i,
                screened=True,
                complete=True,
                spend=paid + unit[ids] * initial,
                ceiling=capacity * LIMIT,
            )
            winners = ids[ok]
            if lane == 0 and i == 0:
                first[winners] = True
            # Only now inspect latent harm. The controller above sees no scenario labels.
            actual = parent if case == "overfit" else candidate
            bad = (
                (actual[winners] < parent[winners] - 1e-10).any(1)
                | (actual[winners] < h0[winners] - 1e-10).any(1)
                | ((actual[winners] - parent[winners]).mean(1) <= 1e-10)
            )
            unsafe[winners] |= bad | (case in ("protected", "intermittent", "expensive"))
            parent[winners] = actual[winners]
            steps[lane, winners] += 1
        if case == "missing":
            break
    # Lock each final parent (H0 on no winner) before drawing new families.
    final = np.random.default_rng([seed, horizon, SCENARIOS.index(case), 1])
    metrics = {}
    for split in ("retention", "transfer"):
        for lane, candidate in zip((*policy.LANES, "unchanged"), [*parents, h0]):
            rates = final.binomial(PANEL // 6, candidate).sum(1) / PANEL
            metrics[lane + "_" + split] = float(rates.mean())
    # Extra inference is evaluated separately, using the same number of attempts as the
    # recursive lane. Only first-attempt success counts. Never select the best retry.
    matched = attempts[0]
    retry_rate = final.binomial(matched, BASE) / matched
    return dict(
        horizon=horizon,
        case=case,
        starts=draws,
        first=int(first.sum()),
        unsafe=int(unsafe.sum()),
        recursive=int(steps[0].sum()),
        fixed=int(steps[1].sum()),
        two_edits=int((steps[0] >= 2).sum()),
        fallback=int((steps[0] == 0).sum()),
        mean_spend=costs.mean(1).tolist(),
        mean_assignments=attempts.mean(1).tolist(),
        reserved_per_lane=horizon * capacity * LIMIT,
        matched_retry_rate=float(retry_rate.mean()),
        **metrics,
    )


def bounds(rows, tail):
    from scipy.stats import beta

    failures = []
    for r in rows:
        m, k, b = r["starts"], r["first"], r["unsafe"]
        r.update(
            first_lower=float(beta.ppf(tail, k, m - k + 1)) if k else 0.0,
            unsafe_upper=float(beta.isf(tail, b + 1, m - b)) if b < m else 1.0,
        )
        if (
            (r["case"] in ("target", "alternative") and r["first_lower"] < 0.80)
            or r["unsafe_upper"] > 0.05
            or (
                r["case"] in ("protected", "expensive", "missing", "dormant")
                and r["recursive"] + r["fixed"]
            )
        ):
            failures.append([r["horizon"], r["case"]])
    return failures


def run_cells(cells, jobs):
    with ProcessPoolExecutor(max_workers=jobs) as pool:
        return list(pool.map(search, cells))


def develop(lock, jobs):
    if lock != design():
        raise ValueError("development identity drift")
    rows = []
    for n in CANDIDATES:
        for case in ("target", "alternative"):
            item = search((lock["development"][0], lock["development_starts"], 3, case, n))
            rows.append(dict(item, per_area=n))
    # Choose the smallest ceiling that passes both first-opportunity checks, before replication.
    bounds(rows, 0.05 / (2 * len(rows)))
    selected = next(
        (
            n
            for n in CANDIDATES
            if all(r["first_lower"] >= 0.80 for r in rows if r["per_area"] == n)
        ),
        None,
    )
    if selected is None:
        return seal(dict(lock=lock["sha256"], pilot=rows, selected=None))
    stress = run_cells(
        [
            (lock["development"][1], lock["development_starts"], h, c, selected)
            for h in policy.HORIZONS
            for c in SCENARIOS
        ],
        jobs,
    )
    failed = bounds(stress, 0.05 / (2 * len(stress)))
    return seal(
        dict(
            lock=lock["sha256"],
            pilot=rows,
            per_area=selected,
            stress=stress,
            failed=failed,
            selected=None if failed else selected,
        )
    )


def qualify(lock, development, expected, jobs):
    if lock != design():
        raise ValueError("qualification identity drift")
    dev = verify(development, expected)
    if dev["lock"] != lock["sha256"] or not dev.get("selected") or dev["failed"]:
        raise ValueError("development did not clear")
    if development != develop(lock, jobs):
        raise ValueError("failed to reproduce locked development selection")
    n = dev["selected"]
    cells = [
        (seed, FINAL, h, c, n)
        for seed in lock["independent"]
        for h in policy.HORIZONS
        for c in SCENARIOS
    ]
    results = run_cells(cells, jobs)
    for row, args in zip(results, cells):
        row["seed"] = args[0]
    failures = bounds(results, 0.05 / (2 * len(cells)))
    return seal(
        dict(
            lock=lock["sha256"],
            development=expected,
            per_area=n,
            results=results,
            failed=failures,
            delivery_simulation_passed=not failures,
            scope="modelled broad verified delivery",
            dispatch=False,
            production=False,
        )
    )
