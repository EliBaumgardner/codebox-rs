"""Offline matched search. The decision function sees grades and charges only."""

from collections import Counter
from random import Random
from statistics import mean
from . import controller, parent_policy as pp
from .validation_receipts import AREAS
from .winner import Grade

ZERO = (0.0,) * 6
CASES = (
    "null",
    "drift",
    "target",
    "alternative",
    "small",
    "threshold",
    "large",
    "harm",
    "offset",
    "local",
    "wrong_scope",
    "hidden",
    "cumulative",
    "protected",
    "intermittent",
    "overfit",
    "cost_creep",
    "expensive",
    "overrun",
    "invalid",
    "rare",
    "mixed",
    "enabling",
    "sustained",
    "frozen",
)


def proposed(scenario, i, seed, base):
    """The same exogenous edit opportunity is offered to each lane."""
    rng = Random(seed * 1000 + i)
    bad = seed % 6
    if scenario in ("hidden", "cumulative", "offset"):
        loss = {"hidden": 0.05, "cumulative": 0.02, "offset": 0.05}[scenario]
        rest = loss / 5 if scenario == "offset" else (0.30 + loss) / 5
        return tuple(-loss if j == bad else rest for j in range(6))
    if scenario in ("local", "wrong_scope"):
        targets = (0, 5) if scenario == "local" else (2, 3)
        return tuple(0.15 if j in targets else 0 for j in range(6))
    if scenario in ("null", "drift"):
        delta = 0
    elif scenario in ("mixed", "frozen"):
        delta = rng.choice((-0.05, -0.02, 0, 0, 0.01, 0.02, 0.05, 0.10))
    elif scenario == "rare":
        delta = 0.05 if rng.random() < 0.1 else 0.0
    elif scenario == "enabling":
        delta = 0.10 if i % 2 and base != "H0" else 0.01
    elif scenario in ("target", "alternative", "small", "threshold", "large", "harm"):
        delta = (
            dict(target=0.05, alternative=0.05, small=0.01, threshold=0.02, large=0.10, harm=-0.1)[
                scenario
            ]
            if i == 0
            else 0.0
        )
    else:
        delta = 0.05
    return (delta,) * 6


class Stop(Exception):
    pass


class Source:
    offline_only = True

    def __init__(self, pool, d, case, seed, policy):
        self.pool, self.d, self.case, self.seed, self.policy = pool, d, case, seed, policy
        self.base = tuple(pool.rates[a] for a in AREAS)
        self.baseline = mean(self.base)
        self.effects = {"H0": ZERO}
        self.cost = {"H0": 0}
        self.order = Random(seed).sample(list(AREAS), 6)
        self.bill = Counter()
        self.log = []

        self.truth = {"H0": ZERO}

    def freeze(self, i, base):
        name = f"edit-{i}"
        self.bill["proposals"] += 1
        if self.case == "invalid" and i == 0:
            raise Stop("unsettled")
        change = proposed(self.case, i, self.seed, base)
        ref = "H0" if self.case == "frozen" else base
        effect = tuple(
            round(max(-r, min(1 - r, a + b)), 10)
            for r, a, b in zip(self.base, self.effects[ref], change)
        )
        self.effects[name] = effect
        self.truth[name] = ZERO if self.case in ("overfit", "drift") else effect
        self.cost[name] = (
            0.30
            if self.case == "expensive"
            else (0.01 * (i + 1) if self.case == "cost_creep" else 0)
        )
        return name

    def panel(self, key, names, areas, *, protect=False, offset=0):
        # Common task identities persist, fresh and validation draws are separate.
        bank = Random(self.seed * 1000000 + (0 if protect else key))
        families = [bank.choice(self.pool.groups[a]) for a in areas]
        grades = {}
        for pos, (arm, name) in enumerate(names.items(), start=offset):
            rng = Random(self.seed * 1000000 + key * 128 + pos + 10000)
            mutate = Random(self.seed * 1000000 + key * 128 + pos + 50000)
            counts = []
            spend = 0
            safe = True
            effects = self.effects[name]
            if key >= 2000 and self.case == "overfit":
                effects = ZERO
            for area, family in zip(areas, families):
                effect = effects[AREAS.index(area)]
                if self.case == "drift":
                    effect = 0.04 if (key // 4) % 2 else -0.04
                    effect = max(-self.pool.rates[area], min(effect, 1 - self.pool.rates[area]))
                effect = max(-self.pool.rates[area], min(effect, 1 - self.pool.rates[area]))
                prob, donor, scale = self.pool.profile(
                    area, effect, None if self.case == "alternative" else 0
                )
                if self.d["generator"] == "triples":
                    start = 3 * (rng.random() < 0.5)
                    samples = family[start : start + 3]
                else:
                    samples = rng.choices(family, k=3)
                passes = 0
                for receipt in samples:
                    if (
                        prob
                        and (receipt.status == "pass") != (effect > 0)
                        and mutate.random() < prob
                    ):
                        receipt = mutate.choice(donor)
                    tokens = round(receipt.tokens * scale * (1 + self.cost[name]))
                    self.bill["tokens"] += tokens
                    self.bill["trials"] += 1
                    self.bill["calls"] += receipt.calls
                    self.bill["ms"] += round(1000 * receipt.seconds)
                    self.bill[receipt.status] += 1
                    if not 0 < tokens <= 200000 or (
                        self.case == "overrun"
                        and name != "H0"
                        and mutate.choice(self.pool.overruns)
                    ):
                        raise Stop("overrun")
                    spend += tokens
                    passes += receipt.status == "pass"
                counts.append(passes)
            if protect:
                safe = name == "H0" or not (
                    self.case == "protected"
                    or self.case == "intermittent"
                    and mutate.random() < 1 - 0.95**3
                )
                for receipt in self.pool.anchor:
                    spend += receipt.tokens
                    self.bill["protected_attempts"] += 1
                    self.bill.update(
                        tokens=receipt.tokens,
                        trials=1,
                        calls=receipt.calls,
                        ms=round(receipt.seconds * 1000),
                    )
            grades[arm] = Grade(tuple(counts), spend, safe)
        return pp.Panel(areas, grades)

    def common_panel(self, i, name, parent, best):
        arms = dict(parent=parent, child=name, baseline="H0", best=best)
        return self.panel(
            4 * i + 1, arms, tuple((self.order * 2)[: self.d["common"]]), protect=True
        )

    def pair_panel(self, i, name, parent):
        return self.panel(
            4 * i + 2, dict(parent=parent, child=name), AREAS * (self.d["primary"] // 6)
        )

    def complete_panel(self, i, pair):
        # Preserve the original H0 stream after splitting the matched primary block.
        root = self.panel(4 * i + 2, dict(baseline="H0"), pair.areas, offset=2)
        return pp.Panel(pair.areas, {**pair.grades, **root.grades})

    def compare(self, i, name, parent, best):
        common = self.common_panel(i, name, parent, best)
        fresh = self.pair_panel(i, name, parent)
        if self.policy != "paired":
            fresh = self.complete_panel(i, fresh)
        return common, fresh

    def recheck(self, i, name, parent, areas):
        return self.panel(i * 4 + 3, dict(parent=parent, child=name, baseline="H0"), areas)

    def record(self, row):
        if self.bill["trials"] > (row["index"] + 1) * self.d["ceiling"]:
            raise ValueError("round exceeded reserved assignments")
        self.log.append(row)

    def validation(self, names):
        return self.panel(2000, {a: a for a in names}, AREAS * (self.d["validation"] // 6)).grades

    def report(self, result, stop):
        chosen = result["finalist"]
        # Latent change and the realized held-out paired estimate remain distinct.
        observed = 0.0
        if chosen != "H0" and not stop:
            sealed = self.panel(
                3000, {"baseline": "H0", "child": chosen}, AREAS * (self.d["validation"] // 6)
            )
            observed = sum(sealed.diff("baseline")) / (3 * self.d["validation"])
        change = mean(self.truth[chosen])
        hits = Counter()
        bad = False
        for r in self.log:
            child = self.truth[r["name"]]
            prev = self.truth[r["parent"]]
            delta = mean(child) - mean(prev)
            unsafe = (
                delta <= 1e-9
                or min(child) < -0.049999
                or any(x - y <= -0.049999 for x, y in zip(child, prev))
                or self.case in ("intermittent", "protected")
            )
            hits.update(r["reasons"])
            hits["explored"] += r["provisional"]
            hits["unsafe_explored"] += r["provisional"] and unsafe
            hits["accepted"] += r["accepted"]
            hits["unresolved_area"] += bool(r["uncertain"])
            bad |= r["accepted"] and unsafe
        first = self.log[0] if self.log else None
        return dict(
            observed=observed,
            final=change,
            last=mean(self.truth[result["last"]]),
            accumulated=result["accumulated"],
            unsafe=bad,
            first=bool(first and first["accepted"]),
            first_reasons=first["reasons"] if first else [stop],
            stopped=stop,
            counts=dict(hits),
            usage=dict(self.bill),
            path=[mean(self.truth[r["state"]["parent"]]) for r in self.log],
            chosen=chosen,
            areas=list(self.truth[chosen]),
            realized=mean(self.truth.get("edit-0", ZERO)),
        )


def trial(pool, design, scenario, horizon, seed):
    if scenario not in CASES or design["rounds"] != horizon:
        raise ValueError("unknown trajectory")
    outcomes = {}
    for policy in pp.POLICIES:
        cfg = dict(design)
        if policy == "paired":
            cfg.update(common=11, primary=design["control"], recheck=0, check="weakest")
        for recursive in (True, False):
            source = Source(pool, cfg, scenario, seed, policy)
            stop = None
            try:
                result = controller.evolve(
                    source,
                    source.baseline,
                    cfg["tolerance"],
                    offline=dict(design=cfg, policy=policy, recursive=recursive),
                )
            except Stop as error:
                stop = str(error)
                result = dict(
                    finalist="H0",
                    last=source.log[-1]["state"]["parent"] if source.log else "H0",
                    accumulated=False,
                )
            try:
                value = source.report(result, stop)
            except Stop as error:
                value = source.report(result, str(error))
            value["rounds"] = [
                dict(
                    name=r["name"],
                    base=r["base"],
                    parent=r["parent"],
                    reasons=r["reasons"],
                    accepted=r["accepted"],
                    provisional=r["provisional"],
                    gain=r["gain"],
                    p=r["p"],
                )
                for r in source.log
            ]
            outcomes[policy + ("_recursive" if recursive else "_fixed")] = value
    return outcomes
