"""Locked, offline candidate acceptance and search measurements on audited controls."""

from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from dataclasses import replace
from math import ceil
from pathlib import Path
from random import Random
from statistics import mean

from promotion.common import digest, fingerprint, read, write
from . import control_archive, qualification, simulation, transport, winner
from .validation_receipts import AREAS, Pool, Receipt, World

CAP = 200000
REGIMES = ("triples", "draws")
SCENARIOS = (
    "broad",
    "small",
    "large",
    "null",
    "harm",
    "narrow",
    "misplaced",
    "hidden",
    "intermittent",
    "cluster",
    "protected",
    "overfit",
    "multiple",
    "all_good",
    "cascade",
    "expensive",
)


SCENARIOS += ("overrun",)


def controls(protocol, inventory):
    audit = control_archive.audit(protocol, inventory)
    raw = read(inventory / "ledger.json")
    slots = {(r["task"], r["arm"], r["block"]): r for r in raw}
    groups = {a: [] for a in AREAS}
    rows = audit["copies"]["rows"]
    verified = {(r["task"], r["arm"], r["repeat"]): r for r in rows}
    for task in audit["tasks"]:
        name = task["id"]
        if (name, "A", 0) not in verified:
            continue
        family = []
        for arm in ("A", "A2"):
            for i in range(winner.REPEATS):
                r = slots[name, arm, i]
                v = verified[name, arm, i]
                if r["tokens"] != v["tokens"] or r["status"] != v["functional"]:
                    raise ValueError("receipt mismatch")
                family.append(
                    Receipt(v["status"], v["tokens"], r["calls"], r["seconds"])
                )
        groups[task["area"]].append(tuple(family))
    if sum(map(len, groups.values())) != 45:
        raise ValueError("incomplete control data")
    pool = Pool(groups)
    observed = [r for r in audit["adapter"]["rows"] if r["arm"] == "new"]
    if len(observed) != 144 or sum(r["over_reference"] for r in observed) != 3:
        raise ValueError("changed overrun stress inventory")
    pool.overruns = tuple(r["over_reference"] for r in observed)
    return pool, fingerprint(audit)


class Interrupted(Exception):
    pass


class Search:
    def __init__(self, pool, spec, seed):
        self.seed = seed
        self.pool = pool
        self.spec = spec
        self.trial_limit = spec["attempts"]
        self.budget = spec["tokens"]
        self.names = tuple(f"variant{i}" for i in range(spec["count"]))
        self.ids = {name: i + 1 for i, name in enumerate(self.names)}
        self.good = set(Random(seed).sample(self.names, spec["useful"]))
        self.loss_area = Random(seed + 4000000000).choice(AREAS)
        self.locked = None
        self.trials = self.tokens = 0
        self.high = mean(pool.rates.values())
        self.tolerance = spec["tolerance"]

    def effect(self, name, stage):
        case = self.spec["scenario"]
        if name == winner.ROOT or case == "null":
            return (0.0,) * 6
        if case == "harm":
            return (-0.10,) * 6
        if case == "overfit" and stage >= 100:
            return (0.0,) * 6
        if name not in self.good:
            if case in ("hidden", "cascade"):
                loss = 0.10
                if case == "cascade":
                    loss = 0.05
                return tuple(
                    -loss if area == self.loss_area else (0.30 + loss) / 5
                    for area in AREAS
                )
            return (0.0,) * 6
        if case in ("narrow", "misplaced"):
            areas = ("api", "ui")
            if case == "misplaced":
                areas = ("build", "concurrency")
            return tuple(0.15 if area in areas else 0.0 for area in AREAS)
        gain = {"small": 0.02, "large": 0.10}.get(case, 0.05)
        return (gain,) * 6

    def charge(self, total, attempts):
        if (
            self.trials + attempts > self.trial_limit
            or self.tokens + total > self.budget
        ):
            raise Interrupted("budget")
        self.tokens += total
        self.trials += attempts

    def measure(self, stage, names, size, area=None):
        key = self.seed * 1000 + stage
        w = World(self.pool, "raw", key, self.spec["generator"])
        w.ids.update(self.ids)
        grades = {}
        for name in (winner.ROOT, *names):
            shift = self.effect(name, stage)
            receipts = (
                []
                if self.spec["scenario"] == "expensive" and name in self.good
                else None
            )
            if area is None:
                sample = w.draw(8, name, size, shift, receipts)
                counts = sample.counts
                tokens = sample.tokens
            else:
                sample = w.draw(8, name, size * len(AREAS), shift, receipts)
                start = AREAS.index(area) * size
                counts = sample.counts[start : start + size]
                tokens = sum(sample.costs[start : start + size])
            if sample.violation:
                raise Interrupted("overrun")
            if receipts is not None:
                if area is not None:
                    receipts = receipts[start * 3 : (start + size) * 3]
                charges = [ceil(r.tokens * 1.30) for r in receipts]
                if max(charges) > CAP:
                    raise Interrupted("overrun")
                tokens = sum(charges)
            if self.spec["scenario"] == "overrun" and name in self.good:
                rng = Random(key * 100 + self.ids[name])
                if any(rng.choices(self.pool.overruns, k=size * winner.REPEATS)):
                    raise Interrupted("overrun")
            self.charge(tokens, size * winner.REPEATS)
            grades[name] = winner.Grade(counts, tokens)
        return grades

    def screen(self, index, names, size):
        self.charge(
            (len(names) + 1) * sum(r.tokens for r in self.pool.anchor),
            (len(names) + 1) * winner.REPEATS,
        )
        grades = self.measure(index + 1, names, size)
        if self.spec["scenario"] == "protected":
            for name in names:
                grades[name] = replace(grades[name], protected_ok=False)
        return grades

    def freeze(self, name):
        if self.locked is not None or name not in (winner.ROOT, *self.names):
            raise ValueError("invalid or repeated winner")
        self.locked = name

    def protect(self, name, size):
        if name != self.locked:
            raise ValueError("unlocked finalist")
        price = sum(self.pool.anchor[i % winner.REPEATS].tokens for i in range(size))
        self.charge(2 * price, 2 * size)
        case = self.spec["scenario"]
        if case == "protected":
            return False
        if name in self.good and case in ("intermittent", "cluster"):
            units = size
            if case == "cluster":
                units = ceil(size / winner.REPEATS)
            return Random(5000000000 + self.seed).random() < 0.95**units
        return True

    def primary(self, name, size):
        if name != self.locked:
            raise ValueError("unlocked comparison")
        data = self.measure(100, [name], size)
        return data[winner.ROOT], data[name]

    def recheck(self, name, area, size):
        if name != self.locked:
            raise ValueError("runner-up substitution")
        data = self.measure(101, [name], size, area)
        return data[winner.ROOT], data[name]

    def evaluate(self, design):
        try:
            decision = winner.choose(self, self.names, design)
        except Interrupted as stop:
            decision = dict(accepted=False, holds=[str(stop)])
        accepted = decision["accepted"]
        selected = self.locked not in (None, winner.ROOT)
        helpful = self.locked in self.good and self.spec["scenario"] not in (
            "overfit",
            "protected",
            "intermittent",
            "cluster",
            "harm",
            "expensive",
            "null",
        )
        harmful = selected and (
            self.spec["scenario"] in ("harm", "protected")
            or (
                self.spec["scenario"] in ("hidden", "cascade")
                and self.locked not in self.good
            )
            or (
                self.spec["scenario"] in ("intermittent", "cluster")
                and self.locked in self.good
            )
        )
        result = Counter(
            n=1,
            selected=selected,
            selected_good=helpful,
            accepted=accepted,
            useful=accepted and helpful,
            unsafe=accepted and not helpful,
            harmful=accepted and harmful,
            assignments=self.trials,
            tokens=self.tokens,
        )
        result.update(decision["holds"])
        return result


def batch(args):
    pool, spec, offset, count = args
    design = winner.Design(**spec["design"])
    total = Counter()
    for seed in range(offset, offset + count):
        total.update(Search(pool, spec, seed).evaluate(design))
    return total


def compare(pool, schedule, workers):
    result = [Counter() for _ in schedule]
    jobs = []
    width = 100
    for i, spec in enumerate(schedule):
        for start in range(0, spec["starts"], width):
            jobs.append(
                (
                    i,
                    (
                        pool,
                        spec,
                        spec["seed"] + start,
                        min(width, spec["starts"] - start),
                    ),
                )
            )
    with ProcessPoolExecutor(max_workers=workers) as ex:
        for (i, _), row in zip(jobs, ex.map(batch, (j[1] for j in jobs)), strict=True):
            result[i].update(row)
    return [dict(spec=s, counts=dict(r)) for s, r in zip(schedule, result, strict=True)]


def validate(spec):
    if set(spec) != {
        "design",
        "scenario",
        "count",
        "useful",
        "attempts",
        "tokens",
        "seed",
        "starts",
        "generator",
        "tolerance",
    }:
        raise ValueError("unexpected study fields")
    if spec["scenario"] not in SCENARIOS or spec["generator"] not in REGIMES:
        raise ValueError("unknown generator or scenario")
    if any(
        type(spec[k]) is not int or spec[k] < 1
        for k in ("count", "attempts", "tokens", "starts", "seed")
    ):
        raise ValueError("invalid schedule")
    if (
        type(spec["useful"]) is not int
        or not 0 <= spec["useful"] <= spec["count"] <= 64
    ):
        raise ValueError("invalid candidate count")
    if not 0 <= spec["tolerance"] <= 1:
        raise ValueError("invalid tolerance")
    design = winner.Design(**spec["design"])
    if (spec["scenario"] in ("null", "harm") and spec["useful"] != 0) or (
        spec["scenario"] not in ("null", "harm", "cascade", "hidden")
        and not spec["useful"]
    ):
        raise ValueError("scenario and useful count disagree")
    if design.capacity(spec["count"]) > spec["attempts"]:
        raise ValueError("assignment allowance")
    return design


def run(args):
    schedule = read(args.schedule)
    if not schedule or not 1 <= args.jobs <= 8:
        raise ValueError("empty schedule or invalid worker count")
    for spec in schedule:
        validate(spec)
    versions = dict(
        controller=transport.version(),
        qualification=qualification.version(),
        slate=digest(Path(__file__).parents[1] / "slate.py"),
    )
    args.out.mkdir(mode=0o700, parents=True)
    write(args.out / "frozen.json", dict(schedule=schedule, versions=versions))
    pool, inputs = controls(args.protocol, args.inventory)
    results = compare(pool, schedule, args.jobs)
    report = simulation.winner_results(results, versions, inputs)
    if (
        versions["controller"] != transport.version()
        or versions["qualification"] != qualification.version()
    ):
        raise ValueError("study version drift")
    write(args.out / "results.json", report)
    check = qualification.winner_check(report)
    write(args.out / "summary.json", check)
    return check
