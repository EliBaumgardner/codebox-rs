"""Paired synthetic Luna Low receipts. Truth is visible only to the simulator."""

from collections import Counter, defaultdict
from dataclasses import dataclass
from math import isfinite
from random import Random
from statistics import mean

from promotion.common import read, fingerprint
from . import branches as b, luna_branches, selection

AREAS = ("api", "audio", "build", "concurrency", "plugin", "ui")
# The two validation blocks share neither attempt draws nor the final sample.
BLOCK = {
    "root": 0,
    "screen": 1,
    "recheck": 2,
    "validation": 5,
    "fresh": 6,
    "repeat": 7,
    "confirmation": 8,
}
SAVING = {
    "save05": 0.05,
    "save10": 0.10,
    "save20": 0.20,
    "localized_saved": 0.10,
    "cascade": 0.10,
    "protected": 0.10,
    "intermittent": 0.10,
    "expensive": -0.30,
}
CORE = ("null", "five", "localized", "localized_saved")
STRESS = (
    "raw",
    "save05",
    "save10",
    "save20",
    "expensive",
    "cascade",
    "intermittent",
    "protected",
    "invalid",
    "overfit",
    "one_good",
    "drift",
    "harm",
)
GENERATORS = ("triples", "draws")


@dataclass(frozen=True)
class Receipt:
    status: str
    tokens: int
    calls: int
    seconds: float

    def __post_init__(self):
        if (
            self.status not in {"pass", "fail", "missing_edit"}
            or type(self.tokens) is not int
            or not 0 < self.tokens <= 200000
            or type(self.calls) is not int
            or self.calls <= 0
            or not isfinite(self.seconds)
            or not 0 < self.seconds <= 240
        ):
            raise ValueError("unaccounted or invalid development receipt")


class Pool:
    def __init__(self, groups):
        self.groups = groups
        self.donors = {}
        self.rates = {}
        self.means = {}
        self.profiles = {}
        for area in AREAS:
            rows = [r for family in groups[area] for r in family]
            self.rates[area] = mean(r.status == "pass" for r in rows)
            self.means[area] = mean(r.tokens for r in rows)
            for status in ("pass", "fail"):
                self.donors[area, status] = [r for r in rows if r.status == status]
                if not self.donors[area, status]:
                    raise ValueError("missing conditional donor")
        self.anchor = next(
            f[:3]
            for g in groups.values()
            for f in g
            if all(x.status == "pass" for x in f)
        )

    def profile(self, area, effect, saving):
        """Calibrate expected spend analytically, never from the competing arm."""
        key = area, effect, saving
        if key not in self.profiles:
            success = self.rates[area]
            chance = abs(effect) / (1 - success if effect >= 0 else success)
            if not 0 <= chance <= 1:
                raise ValueError("unattainable effect")
            donor = self.donors[area, "pass" if effect >= 0 else "fail"]
            displaced = [
                x.tokens
                for f in self.groups[area]
                for x in f
                if (x.status == "pass") == (effect < 0)
            ]
            expected = self.means[area] + abs(effect) * (
                mean(x.tokens for x in donor) - mean(displaced)
            )
            scale = 1 if saving is None else self.means[area] * (1 - saving) / expected
            self.profiles[key] = (chance, donor, scale)
        return self.profiles[key]


def load(protocol, inventory):
    old, audit = luna_branches.archived(protocol, inventory)
    tasks = read(inventory / "cli-plan.json")["tasks"]
    ledger = read(inventory / "ledger.json")
    rows = {(r["task"], r["arm"], r["block"]): r for r in ledger}
    groups = {a: [] for a in AREAS}
    joined = []
    summary = defaultdict(Counter)
    for task in sorted(tasks, key=lambda x: x["id"]):
        if task["id"] in audit["excluded"]:
            continue
        fam = []
        for arm in ("A", "A2"):
            for block in range(3):
                row = rows[task["id"], arm, block]
                x = Receipt(*(row[k] for k in ("status", "tokens", "calls", "seconds")))
                fam.append(x)
                summary[x.status].update(
                    n=1, tokens=x.tokens, calls=x.calls, ms=round(1000 * x.seconds)
                )
        joined.append(tuple((x.status, x.tokens, x.seconds) for x in fam))
        groups[task["area"]].append(tuple(fam))
    if old != joined or len(rows) != 432:
        raise ValueError("receipt join drift")
    audit.update(
        areas={a: len(g) for a, g in groups.items()},
        by_status=dict(summary),
        augmented=fingerprint(
            [[a, [[vars(r) for r in f] for f in g]] for a, g in groups.items()]
        ),
    )
    return Pool(groups), audit


@dataclass(frozen=True)
class Score(b.Score):
    passes: bytes = b""
    costs: tuple = ()
    calls: int = 0
    recovered: int = 0
    extra_tokens: int = 0
    extra_calls: int = 0


class Limit(Exception):
    """Observed overrun or unresolved reservation. Stop the lane."""


def effects(case, depth, target, good=True):
    if case in ("null", "drift") or (case == "one_good" and not good):
        return (0.0,) * 6
    if case == "harm":
        return (-0.05,) * 6
    if case in ("localized", "localized_saved", "cascade"):
        # Balance the aggregate at +5 points while one area gets worse.
        loss = 0.05 * depth if case == "cascade" else 0.20
        return tuple(-loss if j == target else (0.30 + loss) / 5 for j in range(6))
    return (0.05,) * 6


class World:
    """Identical opportunities on a given seed, regardless of early stopping."""

    def __init__(self, pool, case, seed, generator):
        if generator not in GENERATORS or case not in CORE + STRESS:
            raise ValueError("unknown generator or scenario")
        self.pool, self.case, self.generator = pool, case, generator
        self.seed = seed * 10000
        self.target = Random(self.seed).randrange(6)
        self.good = Random(self.seed + 1).randrange(8)
        self.grid = {}
        self.cache = {}
        self.audits = {}
        self.depth = {b.ROOT: 0}
        self.ids = {b.ROOT: 0}
        self.start()

    def start(self):
        self.locked = None
        self.bill = Counter()
        self.observed = {}
        self.depth = {b.ROOT: 0}

    def propose(self, i, bases, history):
        items = []
        for j, base in enumerate(bases):
            name = f"c{i}_{j}"
            self.ids[name] = 1 + 4 * i + j
            self.depth[name] = 1 + self.depth[base]
            items.append(
                b.Attempt(name, base, ("tool", "observation", "transcript", "tool")[j])
            )
        return items

    def freeze(self, name):
        if self.locked is not None:
            raise ValueError("second finalist")
        self.locked = name

    def latent(self, name, final):
        if name == b.ROOT or (self.case == "overfit" and final):
            return (0.0,) * 6
        return effects(
            self.case, self.depth[name], self.target, self.ids[name] == 1 + self.good
        )

    def families(self, block, n):
        key = 5 if block == 7 else block
        if key not in self.grid:
            rng = Random(self.seed + key + 10)
            self.grid[key] = [
                rng.choice(self.pool.groups[a]) for a in AREAS for _ in range(n // 6)
            ]
        return self.grid[key]

    def score(self, block, name, n):
        effect = self.latent(name, block == 8)
        # A shared block disturbance affects both arms, not the latent effect.
        if self.case == "drift" and block:
            shock = Random(self.seed + block + 30).choice((-0.04, 0.04))
            effect = (shock,) * 6
        key = (block, name, effect)
        if key not in self.cache:
            self.cache[key] = self.draw(block, name, n, effect)
        return self.cache[key]

    def draw(self, block, name, n, effect, control=None):
        root = name == b.ROOT or block == 0
        rng = Random(self.seed + 100 + block * 100 + self.ids[name])
        # Separate streams keep changes in delivery from shifting later baseline draws.
        mutations = Random(self.seed + 2000 + block * 100 + self.ids[name])
        saving = 0 if root else None if self.case == "raw" else SAVING.get(self.case, 0)
        families = self.families(block, n)
        passes = bytearray()
        costs = []
        counts = []
        wrong = missing = calls = recovered = extra_tokens = extra_calls = 0
        seconds = 0.0
        breach = False
        for j, area in enumerate(AREAS):
            chance, donors, scale = self.pool.profile(area, effect[j], saving)
            positive = effect[j] > 0
            for f in families[j * (n // 6) : (j + 1) * (n // 6)]:
                if self.generator == "triples":
                    k = 0 if rng.random() < 0.5 else 3
                    samples = f[k : k + 3]
                else:
                    samples = rng.choices(f, k=3)
                wins = cost = 0
                for x in samples:
                    if (
                        chance
                        and (x.status == "pass") != positive
                        and mutations.random() < chance
                    ):
                        z = mutations.choice(donors)
                        if x.status == "missing_edit":
                            recovered += 1
                            extra_tokens += z.tokens - x.tokens
                            extra_calls += z.calls - x.calls
                        x = z
                    if control is not None:
                        control.append(x)
                    passed = x.status == "pass"
                    passes.append(passed)
                    wins += passed
                    wrong += x.status == "fail"
                    missing += x.status == "missing_edit"
                    charge = round(x.tokens * scale)
                    breach |= not 0 < charge <= 200000
                    cost += charge
                    calls += x.calls
                    seconds += x.seconds
                counts.append(wins)
                costs.append(cost)
        anchored = block not in (0, 8)
        anchor = 3 * anchored
        anchor_cost = 0
        if anchored:
            for x in self.pool.anchor:
                calls += x.calls
                seconds += x.seconds
                anchor_cost += x.tokens
                if not root and (
                    self.case == "protected"
                    or (self.case == "intermittent" and mutations.random() < 0.05)
                ):
                    anchor -= 1
                    wrong += 1
        return Score(
            tuple(counts),
            anchor,
            sum(costs) + anchor_cost,
            wrong,
            missing,
            seconds,
            breach,
            bytes(passes),
            tuple(costs),
            calls,
            recovered,
            extra_tokens,
            extra_calls,
        )

    def measure(self, stage, i, names):
        if stage == "confirmation" and names != (b.ROOT, self.locked):
            raise ValueError("unlocked confirmation")
        block = BLOCK[stage] + (2 * i if stage in ("screen", "recheck") else 0)
        n = b.PANELS.get(stage, 24)
        if block == 1 and self.case == "invalid":
            self.bill["unsettled"] += 1
            raise Limit
        data = {name: self.score(block, name, n) for name in names}
        for x in data.values():
            for field in (
                "tokens",
                "calls",
                "seconds",
                "wrong",
                "missing",
                "recovered",
                "extra_tokens",
                "extra_calls",
            ):
                self.bill[field] += getattr(x, field)
            self.bill["slots"] += len(x.passes) + 3 * (block != 8)
        self.observed[stage] = data
        if any(x.violation for x in data.values()):
            self.bill["overrun"] += 1
            raise Limit
        # IDs identify synthetic assignment blocks. Repeat alone reuses family identities.
        return range(1000 * block, 1000 * block + n), data

    def calibrate(self):
        self.root_bill = Counter()
        self.ids["copy"] = 9
        rows = []
        for name, arm in ((b.ROOT, "baseline"), ("copy", "control")):
            control = []
            s = self.draw(0, name, 12, (0.0,) * 6, control)
            self.root_bill.update(
                tokens=s.tokens, calls=s.calls, seconds=s.seconds, slots=36
            )
            s.validate(12, 0)
            for i, x in enumerate(control):
                rows.append(
                    dict(
                        task=i // 3,
                        repeat=i % 3,
                        arm=arm,
                        passed=x.status == "pass",
                        status=x.status,
                        tokens=x.tokens,
                    )
                )
        return selection.noise(rows, [dict(id=i, family=i) for i in range(12)], 3, 0.05)
