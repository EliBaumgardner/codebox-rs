"""Locked development replay and prospective pricing for Luna Low. No provider access."""

from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from math import log, sqrt
from pathlib import Path
from random import Random
from luna import report
from promotion.common import digest, fingerprint, read, write
from . import branches as b, qualification

CORE = ("null", "five", "five_equal_spend", "enabling")
STRESS = ("mixed", "harm", "expensive", "protected", "overfit", "drift", "invalid")
SEED = 61416000
SCHEMA = "luna-branches-development-1"


def archived(protocol, folder):
    cfg = read(protocol)
    return archived_inputs(cfg["inputs"], folder)


def archived_inputs(inputs, folder):
    history, checks = qualification.archived(inputs)
    plan = read(folder / "cli-plan.json")
    if (
        digest(folder / "cli-plan.json")
        != "4ef59a197fb5953c154859912908ad502b645cf8ab89b6e28dd693b71d0103da"
        or digest(folder / "ledger.json") != checks["inventory_ledger"]
        or digest(folder / "plan.json") != checks["inventory_plan"]
        or plan["model"] != "gpt-6-luna"
        or plan["reasoning_effort"] != "low"
    ):
        raise ValueError("unchanged Luna archive drift")
    rows = report.ledger(plan, folder)
    if rows != read(folder / "ledger.json"):
        raise ValueError("unchanged ledger does not replay")
    families = history["scored"]["families"]
    by_slot = {(r["task"], r["arm"], r["block"]): r for r in rows}
    pool = []
    for name in sorted(families):
        samples = []
        for arm in ("A", "A2"):
            for k, status in enumerate(families[name]["outcomes"][arm]):
                row = by_slot[name, arm, k]
                if (
                    row["status"] != status
                    or status not in report.GRADES
                    or row["tokens"] <= 0
                    or row["over_reference"]
                    or row["seconds"] <= 0
                ):
                    raise ValueError("invalid development evidence")
                samples.append((status, row["tokens"], row["seconds"]))
        pool.append(tuple(samples))
    if len(pool) != 45 or any(len(x) != 6 for x in pool):
        raise ValueError("wrong population")
    return pool, dict(
        model=plan["model"],
        effort=plan["reasoning_effort"],
        assigned=len(rows),
        excluded=checks["excluded"],
        included=6 * len(pool),
        paired_signal=checks["adapter"]["signal"],
        paired_holds=checks["adapter"]["holds"],
        inputs=checks["inputs"],
        records=fingerprint(pool),
    )


class World:
    """Independently draw each arm conditional on a shared development family.

    The two generators reuse intact repeat triples or resample individual
    joint outcome, usage and time receipts. Effects only alter outcomes.
    """

    def __init__(self, pool, scenario, seed, generator):
        self.pool = pool
        self.scenario = scenario
        self.seed = seed
        self.generator = generator
        self.effect = {b.ROOT: 0}
        self.real = {b.ROOT: 0}
        self.locked = None
        self.base = sum(t[0] == "pass" for fam in pool for t in fam) / (6 * len(pool))
        self.grid = {}
        self.cache = {}

    def propose(self, i, bases, history):
        result = []
        for j, base in enumerate(bases):
            name = f"c{i}_{j}"
            rng = Random(1000 * self.seed + 100 * i + j)
            effect = 0.05
            if self.scenario in ("null", "drift"):
                effect = 0
            elif self.scenario == "harm":
                effect = -0.05
            elif self.scenario == "mixed":
                effect = rng.choice([-0.05, -0.02, 0, 0.01, 0.02, 0.05])
            elif self.scenario == "enabling":
                effect = 0.10 if base != b.ROOT else 0
            # A fixed five-point opportunity stays at five points in both cohorts.
            if self.scenario == "mixed":
                effect += self.real[base]
            self.effect[name] = max(-self.base, min(1 - self.base, effect))
            self.real[name] = 0 if self.scenario == "overfit" else self.effect[name]
            result.append(
                b.Attempt(name, base, ("tool", "observation", "transcript", "tool")[j])
            )
        return result

    def freeze(self, finalist):
        self.locked = finalist

    def draw(self, block, name, anchored):
        move = (self.real if block == 7 else self.effect)[name]
        key = block, name, move
        if key in self.cache:
            return self.cache[key]
        index = 0 if name == b.ROOT else 1 + int(name[1]) * 4 + int(name[3])
        rng = Random(self.seed * 1000 + 300 + block * 10 + index)
        cost = wrong = missing = 0
        seconds = 0.0
        shift = (
            0.04
            if self.scenario == "drift" and block % 2
            else -0.04
            if self.scenario == "drift"
            else 0
        )
        change = move + shift
        chance = abs(change) / (1 - self.base if change >= 0 else self.base)
        counts = []
        for family in self.grid[block]:
            total = 0
            if self.generator == "triples":
                start = rng.randrange(2) * 3
                samples = family[start : start + 3]
            else:
                samples = rng.choices(family, k=3)
            for outcome, tokens, elapsed in samples:
                cost += tokens
                seconds += elapsed
                passed = outcome == "pass"
                if rng.random() < chance:
                    passed = change > 0
                if passed:
                    total += 1
                elif outcome == "missing_edit":
                    missing += 1
                else:
                    wrong += 1
            counts.append(total)
        anchor = b.K * anchored
        if anchored:
            # Stable anchor by construction except the explicit harm challenge.
            cost += self.anchor_cost
            seconds += self.anchor_time
            if self.scenario == "protected" and name != b.ROOT:
                anchor -= 1
                wrong += 1
        if name != b.ROOT:
            if self.scenario == "expensive":
                cost = round(cost * 1.3)
            if self.scenario == "five_equal_spend":
                cost = self.draw(block, b.ROOT, anchored).tokens
        value = b.Score(tuple(counts), anchor, cost, wrong, missing, seconds)
        self.cache[key] = value
        return value

    def measure(self, stage, i, names):
        if stage == "confirmation" and names != (b.ROOT, self.locked):
            raise ValueError("unlocked evidence")
        block = {
            "screen": 1 + i * 2,
            "recheck": 2 + i * 2,
            "validation": 6,
            "confirmation": 7,
        }[stage]
        if block not in self.grid:
            self.grid[block] = Random(self.seed * 1000 + 200 + block).choices(
                self.pool, k=b.PANELS[stage]
            )
        if self.scenario == "invalid" and block == 1:
            raise ValueError("unresolved receipt")
        return range(block * 1000, block * 1000 + len(self.grid[block])), {
            n: self.draw(block, n, stage != "confirmation") for n in names
        }

    def calibrate(self):
        self.grid[0] = Random(self.seed * 1000 + 200).choices(
            self.pool, k=b.PANELS["screen"]
        )
        self.anchor_cost = sum(t[1] for t in self.pool[0][:3])
        self.anchor_time = sum(t[2] for t in self.pool[0][:3])
        self.effect["c0_0"] = 0
        a = self.draw(0, b.ROOT, False)
        other = self.draw(0, "c0_0", False)
        from .selection import noise

        tasks = [dict(id=i, family=i) for i in range(len(a.counts))]
        rows = [
            dict(
                task=i,
                arm=arm,
                repeat=j,
                tokens=1,
                status="pass" if j < x else "fail",
                passed=j < x,
            )
            for arm, score in (("baseline", a), ("control", other))
            for i, x in enumerate(score.counts)
            for j in range(b.K)
        ]
        return noise(rows, tasks, b.K, b.ALPHA)


def batch(job):
    pool, scenario, generator, start, n = job
    totals = {lane: Counter() for lane in b.LANES}
    contrasts = Counter()
    for seed in range(start, start + n):
        world = World(pool, scenario, seed, generator)
        tolerance = world.calibrate()
        quality = {}
        any_false = False
        for lane in b.LANES:
            counts = totals[lane]
            counts["tolerance"] += tolerance
            world.locked = None
            try:
                run = b.tournament(world, lane, tolerance)
            except ValueError as exc:
                if str(exc) != "unresolved receipt":
                    raise
                counts["interrupted"] += 1
                continue
            name = run["finalist"]
            truth = world.real[name]
            quality[lane] = truth if run["nomination"] else 0
            counts["any_extension"] += any(a.base != b.ROOT for a in run["history"])
            counts["harmful_extension"] += any(
                world.real[a.base] < 0 for a in run["history"]
            )
            counts["rechecked"] += any(
                d["stage"] == "recheck" and d["kept"] for d in run["decisions"]
            )
            counts["finalist"] += name != b.ROOT
            counts["locked_gain"] += truth
            false = run["nomination"] and truth <= 0
            any_false |= false
            counts["false_nomination"] += false
            counts["detected"] += run["nomination"] and truth > 0
            counts["retained_gain"] += quality[lane]
            counts["marked"] += run["signal"]
            for k in ("slots", "tokens", "wrong", "missing", "seconds"):
                counts[k] += run[k]
            counts["max_slots"] = max(counts["max_slots"], run["slots"])
        if len(quality) == 4:
            contrasts["any_false"] += any_false
            contrasts["branch_vs_strict"] += (
                quality["branch_recursive"] - quality["strict_recursive"]
            )
            contrasts["inherited_vs_fixed"] += (
                quality["branch_recursive"] - quality["branch_fixed"]
            )
    return generator + "/" + scenario, dict(
        first_seed=start,
        n=n,
        contrasts=dict(contrasts),
        lanes={k: dict(v) for k, v in totals.items()},
    )


def run(protocol, folder, out):
    pool, checks = archived(protocol, folder)
    out.mkdir(mode=0o700, parents=True)
    jobs = []
    for g, generator in enumerate(("triples", "draws")):
        for j, label in enumerate(CORE + STRESS):
            count = 10000 if label in CORE else 1000
            jobs.append((pool, label, generator, SEED + g * 1000000 + j * 10000, count))
    from . import branches

    manifest = dict(
        id=SCHEMA,
        scope="offline",
        authority=False,
        model=checks,
        panels=b.PANELS,
        repeats=b.K,
        lanes=b.LANES,
        maximum_per_lane=b.LIMIT,
        alpha=b.ALPHA,
        power=0.8,
        protocol=fingerprint(
            [
                digest(Path(__file__)),
                digest(Path(branches.__file__)),
                qualification.version(),
            ]
        ),
        schedules=[list(job[1:]) for job in jobs],
    )
    write(out / "manifest.json", manifest)
    with ProcessPoolExecutor(max_workers=3) as processes:
        results = dict(processes.map(batch, jobs))
    holds = []
    for name, row in results.items():
        n = row["n"]
        # Two predeclared rate endpoints in each of two generating models.
        radius = sqrt(log(4 / 0.05) / (2 * n))
        lane = row["lanes"]["branch_recursive"]
        if name.endswith("/null"):
            row["risk_upper"] = min(1, row["contrasts"]["any_false"] / n + radius)
            if row["risk_upper"] > 0.05:
                holds.append("null risk " + name)
        if name.endswith("/five"):
            row["power_lower"] = max(0, lane["detected"] / n - radius)
            if row["power_lower"] < 0.8:
                holds.append("five-point sensitivity " + name)
        if name.endswith("/protected") and any(
            r["finalist"] for r in row["lanes"].values()
        ):
            raise ValueError("protected loss admitted")
        if name.endswith("/invalid") and any(
            r["interrupted"] != n for r in row["lanes"].values()
        ):
            raise ValueError("invalid evidence admitted")
    result = dict(
        manifest=fingerprint(manifest),
        results=results,
        holds=holds,
        production=False,
        live_search=False,
        decision="retain",
    )
    write(out / "results.json", result)
    return result
