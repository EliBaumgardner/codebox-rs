"""Fixed-slate research. No provider dispatch, qualification or parent changes."""

from collections import Counter, namedtuple
from math import ceil
from pathlib import Path
from random import Random
from statistics import mean

from promotion.common import read
from rrsi import branches as b
from rrsi.discovery import Rank
from rrsi.validation_receipts import AREAS, World, Pool, Limit, load

POLICIES = (
    "leaders",
    "wide",
    "progressive",
    "unmatched",
    "diverse",
    "focused",
    "price",
)
PRIMARY = ("broad", "narrow", "price")
STRESS = (
    "wrong_scope",
    "decoys",
    "hidden",
    "null",
    "protected",
    "invalid",
    "shock",
    "small",
)
SLOTS = 1065
CAP = 200000
Record = namedtuple("Record", "status tokens calls seconds")
NAMES = tuple(f"c{i}_{j}" for i in range(2) for j in range(4))
PROPOSALS = {
    name: b.Attempt(name, b.ROOT, ("tool", "observation", "transcript", "tool")[i % 4])
    for i, name in enumerate(NAMES)
}
# Common first and validation panels. Use the same prefix *within* each area.
PANELS = {
    "screen": 30,
    "recheck": 18,
    "validation": 24,
    "a": 12,
    "b": 24,
    "c": 12,
    "d": 24,
}


def inputs(protocol, inventory):
    pool, identity = load(protocol, inventory)
    previous = read(inventory / "ledger.json")
    maximum = max(
        mean(
            r["tokens"]
            for r in previous
            if r["arm"] == arm and r["task"] not in identity["excluded"]
        )
        for arm in ("A", "A2")
    )
    cfg = read(protocol)["inputs"]
    arms = read(Path(cfg["ledger"]))
    plan = read(Path(cfg["protocol"]))
    rows = {
        (r["task"], r["block"]): r
        for r in arms
        if r["arm"] == "new" and r["status"] != "unrun"
    }
    excluded = {t for (t, _), r in rows.items() if r["tokens"] > CAP}
    if (
        len(rows) != 144
        or len(excluded) != 3
        or any(
            r["seconds"] > 240
            or r["status"] not in ("pass", "fail")
            or not r["tokens"]
            or not r["calls"]
            for r in rows.values()
        )
    ):
        raise ValueError("unexpected state-aware population")

    def adapter(drop):
        groups = {area: [] for area in AREAS}
        for t in plan["tasks"]:
            if drop and t["id"] in excluded:
                continue
            f = tuple(
                Record(*(rows[t["id"], j][k] for k in Record._fields)) for j in range(3)
            )
            groups[t["area"]].append(f)
        return Pool(groups)

    old_cap = ceil(maximum * SLOTS)
    new_cap = ceil(mean(r["tokens"] for r in rows.values()) * SLOTS)
    identity.update(
        excluded_conditional=sorted(excluded), old_cap=old_cap, new_cap=new_cap
    )
    return {
        "triples": (pool, old_cap),
        "draws": (pool, old_cap),
        "conditional": (adapter(True), new_cap),
        "uncensored": (adapter(False), new_cap),
    }, identity


class Profile:
    """Only change expected price in the explicit price and decoy challenges."""

    def __init__(self, pool, saving):
        self.pool = pool
        self.saving = saving
        self.anchor = pool.anchor

    def profile(self, area, effect, _):
        return self.pool.profile(area, effect, self.saving)


class Completed(Exception):
    """The historical tournament stops at freeze, before any independent scoring."""


def scope(d):
    k = len(d) // 6
    return sum(d[:k]) + sum(d[-k:])


def order(items, gains, costs, price):
    """Among strictly positive gains, the cheapest Pareto point maximizes savings."""

    def key(x):
        g, c = gains[x], costs[x]
        if price and g > 0:
            return (0, c, -g, x)
        return (1, -g, c, x)

    return sorted(items, key=key)


class Slate:
    def __init__(self, pool, cap, case, generator, seed):
        self.world = World(
            pool, "raw", seed, "triples" if generator == "triples" else "draws"
        )
        self.world.ids.update({x: i + 1 for i, x in enumerate(NAMES)})
        self.pool = pool
        self.case = case
        self.cap = cap
        self.seed = seed
        self.good = (
            NAMES[self.world.good]
            if case not in ("null", "invalid", "protected")
            else None
        )
        self.cache = {}
        self.scores = {}
        # Always use the full original receipt on an overrun, even in calibration.
        self.root = Counter()
        self.ready = True
        for arm in (b.ROOT, "copy"):
            self.world.ids["copy"] = 9
            x = self.world.draw(0, arm, 12, (0.0,) * 6)
            self.root.update(
                slots=36, tokens=x.tokens, calls=x.calls, seconds=x.seconds
            )
            if x.violation:
                self.ready = False
        self.tolerance = self.world.calibrate() if self.ready else 0

    def outcome(self, name, stage):
        target = name == self.good
        gain = (0.0,) * 6
        saving = None
        if self.case == "price":
            gain = (0.05,) * 6
            if name != b.ROOT:
                saving = 0.1 if target else -0.02
        elif self.case == "decoys":
            gain = ((0.05 if target else 0.0),) * 6
            if name != b.ROOT:
                saving = 0 if target else 0.1
        elif self.case == "hidden" and not target:
            gain = tuple(-0.10 if i == self.world.target else 0.08 for i in range(6))
        elif target:
            if self.case in ("narrow", "wrong_scope"):
                indices = (0, 5) if self.case == "narrow" else (2, 3)
                gain = tuple(0.15 if i in indices else 0 for i in range(6))
            else:
                gain = ((0.02 if self.case == "small" else 0.05),) * 6
        if name == b.ROOT:
            gain = (0.0,) * 6
        if self.case == "shock" and stage in ("c", "d", "recheck"):
            gain = tuple(g - 0.04 for g in gain)
        return gain, saving

    def bank(self, stage, name, independent):
        key = stage, name, independent
        if key not in self.cache:
            effect, saving = self.outcome(name, stage)
            w = self.world
            idx = list(PANELS).index(stage) + 11
            # Reserve the legacy block IDs (7 reuses 5). Here blocks 11..17
            # all have anchors. Separate family streams from the receipt streams.
            arm = w.ids[name] if independent else 0
            rng = Random(self.seed * 10000 + 4000 + idx * 10 + arm)
            size = PANELS[stage]
            w.grid[idx] = [
                rng.choice(self.pool.groups[a]) for a in AREAS for _ in range(size // 6)
            ]
            records = []
            w.pool = Profile(self.pool, saving)
            try:
                score = w.draw(idx, name, size, effect, records)
            finally:
                w.pool = self.pool
            byarea = []
            for j, a in enumerate(AREAS):
                scale = self.pool.profile(a, effect[j], saving)[2]
                block = records[j * (size // 2) : (j + 1) * (size // 2)]
                byarea.append(
                    tuple(
                        Record(r.status, round(r.tokens * scale), r.calls, r.seconds)
                        for r in block
                    )
                )
            if (
                sum(r.tokens for group in byarea for r in group)
                + sum(x.tokens for x in self.pool.anchor)
                != score.tokens
            ):
                raise ValueError("receipt drift")
            self.cache[key] = byarea
        return self.cache[key]

    def block(self, stage, n, names):
        if self.case == "invalid":
            self.bill["invalid"] = 1
            raise Limit
        if n % 6 or n > PANELS[stage] or not n:
            raise ValueError("bad paired panel")
        data = {}
        for name in names:
            independent = (
                self.policy == "unmatched" and stage != "validation" and name != b.ROOT
            )
            areas = self.bank(stage, name, independent)
            key = (stage, name, independent, n)
            if key in self.scores:
                score, charge = self.scores[key]
                if (
                    self.bill["tokens"] + charge["tokens"] + CAP <= self.cap
                    and self.bill["slots"] + charge["slots"] <= SLOTS
                ):
                    data[name] = score
                    self.bill.update(charge)
                    continue
            raw = [r for a in areas for r in a[: n // 2]] + list(self.pool.anchor)
            for r in raw:
                if self.bill["slots"] >= SLOTS or self.bill["tokens"] + CAP > self.cap:
                    self.bill["budget"] = 1
                    raise Limit
                self.bill["slots"] += 1
                self.bill["tokens"] += r.tokens
                self.bill["seconds"] += r.seconds
                self.bill["calls"] += r.calls
                if not 0 < r.tokens <= CAP:
                    self.bill["overrun"] = 1
                    raise Limit
            passed = [int(r.status == "pass") for r in raw]
            counts = tuple(sum(passed[k : k + 3]) for k in range(0, n * 3, 3))
            anchor = 0 if self.case == "protected" and name != b.ROOT else 3
            score = b.Score(
                counts,
                anchor,
                sum(r.tokens for r in raw),
                sum(r.status == "fail" for r in raw) + 3 - anchor,
                sum(r.status == "missing_edit" for r in raw),
                sum(r.seconds for r in raw),
            )
            score.validate(n, 1)
            self.bill.update(wrong=score.wrong, missing=score.missing)
            data[name] = score
            self.scores[key] = (
                score,
                dict(
                    slots=len(raw),
                    tokens=score.tokens,
                    calls=sum(r.calls for r in raw),
                    seconds=score.seconds,
                    wrong=score.wrong,
                    missing=score.missing,
                ),
            )
        return data

    def measure(self, stage, i, names):
        panel = {
            ("screen", 0): "a",
            ("recheck", 0): "b",
            ("screen", 1): "c",
            ("recheck", 1): "d",
        }.get((stage, i))
        if stage == "validation":
            panel = "validation"
        if panel is None:
            raise ValueError("unexpected confirmation access")
        data = self.block(panel, PANELS[panel], names)
        if stage == "recheck":
            self.seen.setdefault("screen", []).extend(names[1:])
            survivors, _ = b.ranked(
                data,
                [PROPOSALS[k] for k in names[1:]],
                self.tolerance,
                False,
                "recheck",
                defer_cost=True,
            )
            self.seen.setdefault("recheck", []).extend(x.name for x in survivors)
        if stage != "validation":
            for name in names[1:]:
                self.gains[name] += sum(b.delta(data[b.ROOT], data[name]))
        else:
            self.seen["validated"] = names[1:]
        return [(panel, j) for j in range(PANELS[panel])], data

    def propose(self, i, bases, history):
        return tuple(PROPOSALS[k] for k in NAMES[i * 4 : i * 4 + 4])

    def freeze(self, name):
        self.chosen = name
        raise Completed

    def historical(self):
        try:
            b.tournament(
                self, "branch_fixed", self.tolerance, review=Rank(self.gains, True)
            )
        except Completed:
            return self.chosen
        raise ValueError("tournament bypassed freeze")

    def race(self):
        wide = self.policy == "wide"
        schedule = (
            [("screen", 30, 2)] if wide else [("screen", 18, 4), ("recheck", 18, 2)]
        )
        schedule.append(("validation", 18 if wide else 24, 1))
        active = list(NAMES)
        costs = Counter()
        for stage, n, keep in schedule:
            final = stage == "validation"
            if final:
                self.seen["validated"] = tuple(active)
            scores = self.block(stage, n, [b.ROOT] + active)
            base = scores[b.ROOT]
            eligible = []
            for name in active:
                x = scores[name]
                d = b.delta(base, x)
                if x.protected < base.protected or (
                    sum(d) <= 0 if final else sum(d) < -self.tolerance * n * 3 - 1e-9
                ):
                    continue
                points = sum(d)
                if self.policy == "focused":
                    points = scope(d)
                elif self.policy == "half":
                    points += scope(d)
                self.gains[name] += points
                costs[name] += x.tokens
                eligible.append(name)
            ranked = order(eligible, self.gains, costs, self.policy == "price")
            if self.policy == "diverse" and stage == "screen":
                chosen = []
                for prefix in ("c0", "c1"):
                    used = set()
                    for name in ranked:
                        if (
                            name.startswith(prefix)
                            and len(used) < 2
                            and PROPOSALS[name].mechanism not in used
                        ):
                            chosen.append(name)
                            used.add(PROPOSALS[name].mechanism)
                ranked = chosen
            active = ranked[:keep]
            self.seen[stage] = tuple(active)
            if wide and stage == "screen":
                self.seen["recheck"] = tuple(active)
            if not active:
                return b.ROOT
        return active[0]

    def select(self, policy):
        if policy not in (*POLICIES, "half"):
            raise ValueError("unknown rule")
        self.policy = policy
        self.bill = Counter()
        self.seen = {}
        self.gains = Counter()
        name = b.ROOT
        if not self.ready:
            self.bill["root_overrun"] = 1
        else:
            try:
                name = self.historical() if policy == "leaders" else self.race()
            except Limit:
                self.bill["interrupted"] = 1
        if self.bill["tokens"] > self.cap or self.bill["slots"] > SLOTS:
            raise ValueError("excess spend")
        # Latent identity enters metrics only after the decision is final.
        for stage in ("screen", "recheck", "validated"):
            self.bill["target_" + stage] = int(self.good in self.seen.get(stage, ()))
        self.bill.update(
            selected=int(name == self.good),
            fallback=int(name == b.ROOT),
            wrong_id=int(name != b.ROOT and name != self.good),
        )
        return self.bill
