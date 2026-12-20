"""Offline matched trajectories. No builder, credentials or private inputs."""

from collections import Counter
from functools import lru_cache
from math import log, sqrt
from random import Random
from statistics import mean
from . import selection, selectors, stability

SCENARIOS = dict(
    harm=-0.10,
    losses=-0.02,
    null=0,
    small=0.01,
    threshold=0.02,
    target=0.05,
    large=0.10,
    expensive=0.05,
    protected=0.05,
    clustered=0.05,
    cost_creep=0.05,
    selective_missing=0.05,
    concentrated=0.05,
    drift=0,
    invalid=0.05,
    mixed=0,
    overfit=0.05,
    enabling=0,
    alternative=0.05,
)
HORIZONS = (3, 10, 25, 50, 100)
FINAL = 10000
# Simultaneous finite-sample bounds over policies, scenarios, horizons,
# two planned analyses and paired contrasts. No early positive decision.
MULTIPLICITY = 2 * len(HORIZONS) * len(SCENARIOS) * len(selectors.POLICIES) ** 2


def interval(value, n, width=1):
    radius = width * sqrt(log(2 * MULTIPLICITY / 0.05) / (2 * n))
    return [max(1 - width, value - radius), min(1, value + radius)]


def winner_results(rows, versions, inputs):
    from collections import Counter
    from promotion.common import fingerprint
    from simulate_evaluation import interval as wilson

    pooled = {}
    for row in rows:
        data = row["counts"]
        spec = row["spec"]
        n, start = spec["starts"], spec["seed"]
        if data["n"] != n or data["accepted"] != data["useful"] + data["unsafe"]:
            raise ValueError("unreconciled winner decisions")
        design = {k: v for k, v in spec.items() if k not in ("starts", "seed")}
        group = pooled.setdefault(
            fingerprint(design), dict(spec=design, counts=Counter(), ranges=[])
        )
        if any(start < hi and lo < start + n for lo, hi in group["ranges"]):
            raise ValueError("overlapping replications")
        group["ranges"].append([start, start + n])
        group["counts"].update(data)
    for row in [*rows, *pooled.values()]:
        data = row["counts"]
        row["estimates"] = {
            k: wilson(data[k], data["n"])
            for k in ("selected_good", "useful", "unsafe", "harmful")
        }
    return dict(
        rows=rows,
        pooled=list(pooled.values()),
        versions=versions,
        inputs=inputs,
        live_search=False,
        production=False,
    )


def population(archive):
    return [
        (
            tuple(int(x == "pass") for x in row["outcomes"]["A"]),
            tuple(int(x == "pass") for x in row["outcomes"]["A2"]),
        )
        for _, row in sorted(archive["scored"]["families"].items())
    ]


class Receipts:
    def __init__(self, rows, cap):
        if type(cap) is not int or not 0 < cap <= 200000:
            raise ValueError("invalid prospective token cap")
        self.cap = cap
        self.records = []
        self.scores = []
        keys = {(r["task"], r["arm"], r["repeat"]): r for r in rows}
        tasks = sorted({r["task"] for r in rows})
        if len(keys) != len(rows) or len(tasks) != 45 or len(keys) != 6 * len(tasks):
            raise ValueError("incomplete prospective input")
        for task in tasks:
            triple = []
            cost = []
            for arm in ("A", "A2"):
                sample = [keys[task, arm, i] for i in range(3)]
                if any(
                    type(r["tokens"]) is not int
                    or not 0 < r["tokens"] <= cap
                    or r["over_reference"]
                    for r in sample
                ):
                    raise ValueError("unchanged receipts exceed prospective cap")
                triple.append(tuple(r["passed"] for r in sample))
                cost.append(
                    (
                        sum(r["tokens"] for r in sample),
                        sum(r["incomplete"] for r in sample),
                    )
                )
            self.records.append(cost)
            self.scores.append(triple)


class Draw(list):
    def __init__(self):
        super().__init__()
        self.prices = []
        self.missed = 0

    def spend(self, start, end):
        portion = self.prices[start:end]
        return sum(a for a, b in portion), sum(b for a, b in portion)


def draw(rng, pool, n, old, new, scenario, base, families):
    pairs = Draw()
    for index in range(n):
        catalog = pool
        if isinstance(pool, Receipts):
            catalog = pool.scores
        index_in_pool = families.randrange(len(catalog))
        a, b = catalog[index_in_pool]
        left = right = (3, 0)
        if isinstance(pool, Receipts):
            left, right = pool.records[index_in_pool]
        if rng.getrandbits(1):
            a, b = b, a
            left, right = right, left
        pairs.prices.append((left[0], right[0]))
        if scenario == "alternative":
            p = (sum(a) + sum(b) + 0.5) / 7
            a = [rng.random() < p for _ in range(3)]
            b = [rng.random() < p for _ in range(3)]
        drift = (0.08 if index % 2 else -0.08) if scenario == "drift" else 0
        effect = new - old
        if scenario == "concentrated":
            effect = effect * 4 if index % 4 == 0 else 0
        if scenario == "clustered":
            effect += 0.1 if (index // 4) % 2 else -0.1

        def count(v, shift):
            # Move only eligible failures or successes. Use a common
            # random number per draw across matched policy trajectories.
            chance = abs(shift) / (1 - base if shift >= 0 else base)
            return sum(
                int(x or u < chance) if shift >= 0 else int(x and u >= chance)
                for x, u in zip(v, [rng.random() for _ in v])
            )

        score = count(a, old + drift), count(b, old + effect + drift)
        if scenario == "selective_missing" and score[0] < 2 and rng.random() < 0.5:
            score = score[0], 0
        pairs.missed += min(right[1], 3 - score[1]) - min(left[1], 3 - score[0])
        pairs.append(score)
    return pairs


def scoped_panel(pairs, count, surcharge=0):
    target = sum(b - a for a, b in pairs[:count])
    other = sum(b - a for a, b in pairs[count:])
    attempts = 3 * len(pairs)
    old, new = pairs.spend(0, len(pairs))
    return stability.Panel(
        target,
        other,
        attempts,
        old,
        new * (1 + surcharge),
        delivery_loss=pairs.missed > 0,
        parent_passes=sum(a for a, _ in pairs),
    )


def trial(pool, design, scenario, horizon, seed):
    """Same proposal opportunities per lane. Hold latent quality outside decisions."""
    if design.get("protocol") == "multigen-offline-v1":
        from . import trajectories

        return trajectories.trial(pool, design, scenario, horizon, seed)
    k = 3
    f, d, r = design["fresh"], design["common"], design["protected"]
    catalog = pool
    if isinstance(pool, Receipts):
        catalog = pool.scores
    base = mean(sum(a) + sum(b) for a, b in catalog) / 6
    if scenario == "alternative":
        base = mean((sum(a) + sum(b) + 0.5) / 7 for a, b in catalog)
    policies = selectors.POLICIES
    results = {}

    @lru_cache(maxsize=1000)
    def matched(key, n, a, b):
        # A common family panel is reused. Both modes draw the same fresh
        # family indices each round, with independent ordering and outcomes.
        family_key = seed * 10000 + ((key % 10000) // 10 + 1 if key % 5 == 3 else 0)
        return draw(Random(key), pool, n, a, b, scenario, base, Random(family_key))

    # Two matched lanes for each policy. Use the four-lane allowance
    # for each prospective control vs challenger comparison.
    for policy in policies:
        counts = Counter()
        accepted_any = False
        for recursive in (True, False):
            state = dict(parent="H0", best="H0", high=base, accepted=[])
            quality = {"H0": 0}
            truth = {"H0": 0}
            sandbox = None
            best = 0
            for i in range(horizon):
                key = seed * 10000 + i * 10 + int(recursive) * 5
                rng = Random(key)
                parent = state["parent"] if recursive else "H0"
                start = sandbox or parent
                sandbox = None
                move = SCENARIOS[scenario]
                if scenario == "mixed":
                    move = rng.choice([-0.10, -0.02, 0, 0.01, 0.05, 0.10])
                if scenario == "enabling":
                    move = 0.10 if start != "H0" else 0
                if scenario == "invalid" and rng.random() < 0.12:
                    counts["interruptions"] = 1
                    counts["proposals"] += 1
                    counts["assignments"] += 1
                    counts["unknown_spend"] += 1
                    break
                candidate = str(i)
                old = quality[parent]
                new = max(-base, min(1 - base, quality[start] + move))
                quality[candidate] = new
                truth[candidate] = 0 if scenario == "overfit" else new
                best = max(best, truth[candidate])
                counts["proposals"] += 1
                counts["assignments"] += 4 * (d + r) * k
                surcharge = (
                    0.3
                    if scenario == "expensive"
                    else 0.01 * (i + 1)
                    if scenario == "cost_creep"
                    else 0
                )
                counts["token_units"] += (4 + surcharge) * (d + r) * k
                # Same four-way screen as live, with stable protected controls.
                common_data = matched(key + 1, d, old, new)
                controls = matched(key + 2, d, 0, quality[state["best"]])
                scores = dict(
                    parent=sum(a for a, b in common_data) / (k * d),
                    child=sum(b for a, b in common_data) / (k * d),
                    baseline=sum(a for a, b in controls) / (k * d),
                    best=sum(b for a, b in controls) / (k * d),
                )
                parent_price, child_price = common_data.spend(0, d)
                root_price, best_price = controls.spend(0, d)
                counts["ordinary_tokens"] += (
                    root_price
                    + best_price
                    + parent_price
                    + child_price * (1 + surcharge)
                )
                spend = dict(parent=parent_price, baseline=root_price, best=best_price)
                common_args = (
                    scores,
                    state["high"],
                    design["tolerance"],
                    {
                        a: scenario == "protected"
                        for a in ("baseline", "parent", "best")
                    },
                    {
                        a: surcharge > 0 or child_price > price
                        for a, price in spend.items()
                    },
                    False,
                )
                holds = selection.common_holds(*common_args)
                scoped = policy == "stability" and design.get("target_count", 0) > 0
                rejected = holds
                if scoped:
                    rejected = selection.common_holds(*common_args, provisional=True)
                common = dict(scores=scores, holds=holds, branch_holds=rejected)
                paired = None
                if recursive and i == 0:
                    counts["first_survives"] = int(not rejected)
                    # Independently isolate selector power on the same frozen
                    # first proposal, even if a common check would preclude it.
                    # This counterfactual never enters the simulated ledger.
                    frozen = matched(key + 3, f, old, new)
                    for look in selectors.schedule(policy, f):
                        diagnostic, _ = selectors.assess(
                            policy,
                            frozen[:look],
                            k,
                            design["alpha"],
                            design["lanes"] * horizon,
                            f,
                            design["tolerance"],
                        )
                        if diagnostic != "continue":
                            break
                    counts["selector_only"] = int(diagnostic == "gain")
                    counts["realized"] = sum(b - a for a, b in frozen) / (k * f)
                if rejected:
                    counts["common_vetoes"] += 1
                else:
                    pairs = matched(key + 3, f, old, new)
                    previous = 0
                    for look in selectors.schedule(policy, f):
                        counts["looks"] += 1
                        counts["assignments"] += 2 * k * (look - previous)
                        counts["token_units"] += 2 * k * (look - previous)
                        previous = look
                        signal, _ = selectors.assess(
                            policy,
                            pairs[:look],
                            k,
                            design["alpha"],
                            design["lanes"] * horizon,
                            f,
                            design["tolerance"],
                        )
                        old_price, new_price = pairs.spend(0, look)
                        if signal != "continue" or new_price > old_price:
                            break
                    counts["ordinary_tokens"] += old_price + new_price
                    price_holds = []
                    if new_price > old_price:
                        price_holds.append("increased tokens")
                    if policy == "hybrid" and look == f:
                        prior, current = pairs.spend(
                            selectors.schedule(policy, f)[0], look
                        )
                        if current > prior:
                            price_holds.append("increased tokens")
                    counts["inconclusive"] += signal == "inconclusive"
                    counts["false_harm"] += signal == "harm" and new >= old
                    paired = dict(
                        signal=signal,
                        holds=price_holds,
                        nominate=signal == "gain" and not price_holds,
                        sandbox=signal == "explore" and not price_holds,
                    )
                    if scoped:
                        size = design["target_count"]
                        first = scoped_panel(common_data, size, surcharge)
                        second = scoped_panel(pairs, size)
                        audit = stability.review(
                            first, second, design["tolerance"], design["saving"]
                        )
                        paired["stability"] = audit
                decision = selection.advance(
                    state,
                    candidate,
                    common,
                    paired,
                    inherit=recursive,
                    can_extend=start == parent and i + 1 < horizon,
                )
                if decision["provisional"]:
                    sandbox = candidate
                    counts["explorations"] += 1
                    counts["first_provisional"] += int(i == 0)
                state = decision["state"]
                if decision["accepted"]:
                    accepted_any = True
                    counts["accepted"] += 1
                    if truth[candidate] <= truth[parent]:
                        counts["any_false"] = 1
                    if truth[candidate] < truth[parent]:
                        counts["any_harm"] = 1
                    if truth[candidate] > truth[parent]:
                        counts["discovery"] = 1
                    if recursive and i == 0:
                        counts["first"] = 1
            if recursive:
                final = truth[state["parent"]]
                counts["final_quality"] = base + final
                counts["regret"] = best - final
            else:
                counts["fixed_quality"] = base + truth[state["best"]]
            if counts["interruptions"]:
                break
        counts["zero"] = int(not accepted_any)
        results[policy] = counts
    return results


def compare(pool, design, scenario, horizon, seeds):
    totals = {p: Counter() for p in selectors.POLICIES}
    for seed in seeds:
        batch = trial(pool, design, scenario, horizon, seed)
        for policy, result in batch.items():
            result["study_false"] = int(
                bool(
                    result["any_false"]
                    or (design["lanes"] == 4 and batch["paired"]["any_false"])
                )
            )
            totals[policy].update(result)
    n = len(seeds)
    output = {}
    for p, s in totals.items():
        metrics = {
            key: s[key] / n
            for key in (
                "study_false",
                "any_false",
                "any_harm",
                "discovery",
                "first",
                "first_survives",
                "selector_only",
                "realized",
                "zero",
                "accepted",
                "common_vetoes",
                "looks",
                "assignments",
                "token_units",
                "ordinary_tokens",
                "proposals",
                "explorations",
                "first_provisional",
                "interruptions",
                "unknown_spend",
                "inconclusive",
                "false_harm",
                "final_quality",
                "fixed_quality",
                "regret",
            )
        }
        bounds = {
            key: interval(metrics[key], n)
            for key in (
                "first",
                "first_survives",
                "selector_only",
                "any_false",
                "any_harm",
                "study_false",
            )
        }
        # The joint replay uses matched outcomes. Also cover arbitrary dependence
        # between lanes when comparing the two actual strategies.
        bounds["risk_upper"] = min(
            1,
            bounds["any_false"][1]
            + (
                interval(totals["paired"]["any_false"] / n, n)[1]
                if design["lanes"] == 4 and p != "paired"
                else 0
            ),
        )
        diff = (s["final_quality"] - totals["paired"]["final_quality"]) / n
        # Paired difference as a fraction of the common maximum solver
        # allocation. The study reports proposal and build counts separately.
        ceiling = (
            2
            * horizon
            * 3
            * (4 * (design["common"] + design["protected"]) + 2 * design["fresh"])
        )
        saving = (totals["paired"]["assignments"] - s["assignments"]) / (ceiling * n)
        output[p] = dict(
            saving=saving,
            saving_interval=interval(saving, n, 2),
            completed=n,
            means=metrics,
            bounds=bounds,
            paired_difference=diff,
            paired_interval=interval(diff, n, 2),
        )
    return output

def objective_trial(design, horizon, scenario, seed):
    """Matched development stress. The controller sees sample results, never latent area effects."""
    from .controller import objective_gate
    n = design["families"]
    rng = Random(seed)
    baseline = (design["base"],)*6
    parent = dict(recursive=baseline, fixed=baseline, retries=baseline)
    counts = Counter()
    for generation in range(horizon):
        # Same proposal opportunity and resources. Fixed always builds on H0.
        move = dict(hidden=(-.05, .07, .07, .07, .07, .07), slow_loss=(-.01,)*6,
                    null=(0.,)*6, cost_only=(0.,)*6, dormant=(0.,)*6).get(scenario, (.05,)*6)
        unit = rng.randint(70, 120)
        cost = unit * n * 2
        if scenario == "cost_only":
            cost = cost * 3 // 4
        if scenario == "expensive":
            cost *= 3
        counts["reserved"] += design["limit"]
        if cost > design["limit"]:
            counts["overrun"] += 1
            break
        counts["spent_per_lane"] += cost
        for lane, reference in parent.items():
            source = reference if lane == "recursive" else baseline
            candidate = tuple(min(1., max(0., x+y)) for x, y in zip(source, move)) if lane != "retries" else baseline
            wins = losses = worst = 0
            for area, (p, c) in enumerate(zip(reference, candidate)):
                # Construct a valid paired binary distribution at each marginal.
                discord = min(max(abs(c-p), design["discordance"]), c+p, 2-c-p)
                w = lost = 0
                for _ in range(area, n, 6):
                    draw = rng.random()
                    if draw < (discord+c-p)/2:
                        w += 1
                    elif draw < discord:
                        lost += 1
                wins += w
                losses += lost
                worst = max(worst, lost-w)
            # Observable protected control, separate from latent one-area harm.
            lost_control = scenario == "protected" and lane != "retries" and rng.random() < .5
            verdict = objective_gate(wins=wins, losses=losses, families=n, alpha=.05/(2*horizon),
                                     minimum=design["minimum"], protected_losses=int(lost_control),
                                     worst_area_loss=worst, spend=cost, limit=design["limit"],
                                     missing=scenario=="missing", active=scenario!="dormant")
            if verdict == "nominate":
                counts[lane+"_nominations"] += 1
                if lane == "retries":
                    continue
                counts["first"] |= int(generation == 0 and lane == "recursive")
                counts["any_unsafe"] |= int(scenario in ("null", "protected", "cost_only") or
                                            any(c < p or c < h for c, p, h in zip(candidate, reference, baseline)))
                parent[lane] = candidate
        if scenario == "missing":
            counts["invalid"] += 1
            break
    # Lock finalists before drawing different retention and transfer families.
    test = Random(str(seed)+"/final")
    for split in ("transfer", "retention"):
        for i in range(n):
            x = test.random()
            for lane, finalist in parent.items():
                counts[lane+"_"+split] += x < finalist[i % 6]
    counts["no_winner"] = int(not counts["recursive_nominations"])
    return counts
