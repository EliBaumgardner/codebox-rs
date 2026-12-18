"""Budgeted, deterministic offline search refinement on the verified development archive."""

from collections import Counter
import gzip
import os
from promotion.common import canonical
from concurrent.futures import ProcessPoolExecutor
from math import sqrt, log
from statistics import mean
from promotion.common import read, write, fingerprint, digest
from . import qualification, simulation, study, transport, winner_study, lineage
from .parent_policy import POLICIES
from .trajectories import CASES
from .validation_receipts import GENERATORS


def total(items):
    result = Counter()
    for x in items:
        result.update(x)
    return dict(result)


def batch(job):
    pool, d, case, start, n, multiplicity, folder = job
    h = d["rounds"]
    samples = []
    path = folder / f"{start}.jsonl.gz"
    tmp = path.with_suffix(".partial")
    with (
        tmp.open("wb") as f,
        gzip.GzipFile(filename="", fileobj=f, mode="wb", compresslevel=1, mtime=0) as trace,
    ):
        for i in range(start, start + n):
            row = simulation.trial(pool, d, case, h, i)
            trace.write(canonical(dict(seed=i, lanes=row)) + b"\n")
            for lane in row.values():
                del lane["rounds"]
            samples.append(row)
    os.replace(tmp, path)
    radius = sqrt(log(2 * multiplicity / d["alpha"]) / (2 * n))

    def bound(numbers, lo=0, hi=1):
        avg = mean(numbers)
        return [max(lo, avg - (hi - lo) * radius), min(hi, avg + (hi - lo) * radius)]

    def contrast(a, b):
        return bound((r[a]["observed"] - r[b]["observed"] for r in samples), -2, 2)

    lanes = {}
    for lane in samples[0]:
        records = [s[lane] for s in samples]
        usage = total(r["usage"] for r in records)
        completed = [r for r in records if not r["stopped"]]
        c = len(completed)
        lanes[lane] = dict(
            first=sum(r["first"] for r in records),
            first_bounds=bound(r["first"] for r in records),
            realized=mean(r["realized"] for r in records),
            final=mean(r["final"] for r in records),
            last=mean(r["last"] for r in records),
            observed=mean(r["observed"] for r in records),
            transfer=bound((r["observed"] for r in records), -1, 1),
            interrupted_range=[
                (sum(r["observed"] for r in completed) + k * (n - c)) / n for k in (-1, 1)
            ],
            path=[mean(r["path"][j] for r in completed) for j in range(h)] if c else [],
            areas=[mean(r["areas"][j] for r in records) for j in range(6)],
            accumulated=sum(r["accumulated"] for r in records),
            unsafe=sum(r["unsafe"] for r in records),
            stops=dict(Counter(r["stopped"] for r in records if r["stopped"])),
            usage=usage,
            counts=total(r["counts"] for r in records),
            first_reasons=total(Counter(r["first_reasons"]) for r in records),
            efficiency=usage.get("pass", 0) * 1e6 / usage["tokens"]
            if usage.get("tokens")
            else None,
        )
    rates = {}
    joint = {}
    inheritance = {}
    selection = {}
    for p in POLICIES:
        keys = [k for k in lanes if k.split("_")[0] in (p, "paired")]
        rates[p] = mean(any(s[k]["unsafe"] for k in keys) for s in samples)
        joint[p] = bound(any(s[k]["unsafe"] for k in keys) for s in samples)
        inheritance[p] = contrast(p + "_recursive", p + "_fixed")
        selection[p] = contrast(p + "_recursive", "paired_recursive")
    return dict(
        case=case,
        start=start,
        n=n,
        generator=d["generator"],
        horizon=h,
        lanes=lanes,
        joint=joint,
        unsafe_rates=rates,
        inheritance=inheritance,
        selection=selection,
        raw_digest=digest(path),
    )


def summarize(rows, spec, final):
    result = {}
    for p in POLICIES:
        group = [x["lanes"][p + "_recursive"] for x in rows]
        adverse = [
            x
            for x in rows
            if x["case"] in ("hidden", "cumulative", "mixed", "intermittent", "null")
        ]
        target = [x["lanes"][p + "_recursive"] for x in rows if x["case"] == "target"]
        pilot = set()
        for row in rows:
            q = row["lanes"][p + "_recursive"]
            if row["case"] in ("target", "alternative") and q["first"] / row["n"] < 0.80:
                pilot.add("five-point detection")
            if (
                row["case"]
                in (
                    "null",
                    "drift",
                    "hidden",
                    "cumulative",
                    "mixed",
                    "offset",
                    "intermittent",
                    "overfit",
                    "wrong_scope",
                )
                and row["unsafe_rates"][p] > 0.05
            ):
                pilot.add("whole-search risk")
            if row["case"] in ("protected", "expensive") and q["counts"].get("accepted"):
                pilot.add("hard veto")
        mixed = [x["lanes"] for x in rows if x["case"] == "mixed"]
        if any(
            m[p + "_recursive"]["observed"] <= max(0, m[p + "_fixed"]["observed"])
            or not m[p + "_recursive"]["accumulated"]
            for m in mixed
        ):
            pilot.add("transfer or inheritance")
        formal = qualification.refinement_check(rows, spec, p)
        result[p] = dict(
            failures=formal if final else sorted(pilot),
            bound_failures=formal,
            target=[x["first"] for x in target],
            peak_unsafe=max(x["lanes"][p + "_recursive"]["unsafe"] / x["n"] for x in adverse),
            accumulated=sum(x["accumulated"] for x in group),
            mixed_gain=mean(
                x["lanes"][p + "_recursive"]["observed"] for x in rows if x["case"] == "mixed"
            ),
            tokens=sum(x["usage"].get("tokens", 0) for x in group),
        )
    return result


def relevant(cfg, previous):
    if cfg["trigger"] == "baseline":
        return True
    if not previous:
        return False
    problems = {
        reason for r in previous for p in POLICIES[1:] for reason in r["summary"][p]["failures"]
    }
    if cfg["trigger"] in ("risk", "retention") and any(
        r["summary"][p]["peak_unsafe"] > 0 for r in previous for p in POLICIES[1:]
    ):
        return True
    return {
        "signal": "five-point detection",
        "sensitivity": "five-point detection",
        "risk": "whole-search risk",
        "retention": "whole-search risk",
    }[cfg["trigger"]] in problems


def run(args):
    spec = study.refinement_plan(read(args.manifest))
    if not 1 <= args.jobs <= 8:
        raise ValueError("invalid parallelism")
    pool, audit = winner_study.controls(args.protocol, args.inventory)
    versions = dict(controller=transport.version(), qualification=qualification.version())
    manifest = dict(
        staged=getattr(args, "staged", False),
        spec=spec,
        versions=versions,
        audit=audit,
        protocol=digest(args.protocol),
        inventory=digest(args.inventory / "ledger.json"),
        scenarios=list(CASES),
        generators=list(GENERATORS),
        policies=list(POLICIES),
        starts_at="H0",
        scoring="verified-delivery-v1",
        horizons=list(simulation.HORIZONS),
    )
    out = args.out
    # A unit is a matched trajectory seed across all three paired policy comparisons.
    max_units = spec["max_searches"]
    multiplicity = (
        len(CASES) * len(GENERATORS) * len(spec["designs"]) * len(simulation.HORIZONS) * 2 * 32
    )
    with lineage.exclusive(out, manifest) as journal:
        if not (out / "manifest.json").exists():
            write(out / "manifest.json", manifest)
        if read(out / "manifest.json") != manifest:
            raise ValueError("input drift")
        folder = out / "trajectories"
        folder.mkdir(exist_ok=True)
        reviews = []
        skipped = []
        used = 0
        prices = [
            [study.refinement_price(spec, c, h) for h in simulation.HORIZONS]
            for c in spec["designs"]
        ]

        def evaluate(index, h, n, rep, phase, workers):
            nonlocal used
            cfg = spec["designs"][index]
            plan = dict(
                cfg,
                staged=manifest["staged"],
                rounds=h,
                protocol=spec["version"],
                **{k: spec[k] for k in ("tolerance", "margin", "alpha", "validation")},
            )
            jobs = []
            label = f"{phase}-{index}-{h}-{rep}"
            for gen in GENERATORS:
                for case in CASES:
                    begin = spec["seed"] + used
                    jobs.append(
                        (pool, dict(plan, generator=gen), case, begin, n, multiplicity, folder)
                    )
                    used += n
            if used > max_units:
                raise ValueError("unreserved trajectory seeds")

            def compute():
                rows = list(workers.map(batch, jobs))
                return dict(rows=rows, summary=summarize(rows, spec, phase == "final"))

            record = journal.once(label, dict(plan=plan, n=n, end=used), compute)
            for row in record["rows"]:
                if digest(folder / f"{row['start']}.jsonl.gz") != row["raw_digest"]:
                    raise ValueError("trajectory digest changed")
            item = dict(id=label, index=index, summary=record["summary"], hash=fingerprint(record))
            reviews.append(item)
            return item

        complete = False
        with ProcessPoolExecutor(max_workers=args.jobs) as workers:

            def capacity(n):
                return used + n * len(GENERATORS) * len(CASES) <= max_units

            for index, cfg in enumerate(spec["designs"]):
                if (
                    not relevant(cfg, reviews)
                    or not prices[index][0]["attainable"]
                    or not capacity(spec["starts"])
                ):
                    skipped.append(
                        dict(
                            index=index,
                            reason=(
                                "trigger absent"
                                if not relevant(cfg, reviews)
                                else "unattainable paired threshold"
                                if not prices[index][0]["attainable"]
                                else "development seed budget"
                            ),
                        )
                    )
                    continue
                evaluate(index, 3, spec["starts"], 0, "development", workers)
            eligible = [
                (x, p) for x in reviews for p in POLICIES[1:] if not x["summary"][p]["failures"]
            ]
            if eligible:
                pick, policy = max(
                    eligible,
                    key=lambda pair: (
                        pair[0]["summary"][pair[1]]["mixed_gain"],
                        -pair[0]["summary"][pair[1]]["tokens"],
                        pair[1] == "immediate",
                    ),
                )
                chosen = pick["index"]
                journal.once("lock", pick, lambda: dict(index=chosen, policy=policy))
                complete = True
                for phase, ns, reps, horizons in [
                    ("stress", spec["starts"], 1, simulation.HORIZONS[1:]),
                    ("final", simulation.FINAL, 2, simulation.HORIZONS),
                ]:
                    for h in horizons:
                        price = study.refinement_price(spec, spec["designs"][chosen], h)
                        if not price["attainable"] or not capacity(ns * reps):
                            complete = False
                            break
                        for rep in range(reps):
                            row = evaluate(chosen, h, ns, rep, phase, workers)
                            if any(row["summary"][p]["failures"] for p in ("paired", policy)):
                                complete = False
                        if not complete:
                            break
                    if not complete:
                        break
        if (
            transport.version() != versions["controller"]
            or qualification.version() != versions["qualification"]
        ):
            raise ValueError("controller drift")
        holds = []
        if not eligible:
            holds.append("no eligible challenger")
        elif not complete:
            holds.append("incomplete or failed paired qualification")
        if not reviews:
            holds.append("no feasible allocations")
        holds.append("offline only, native work and approved funding required")
        report = dict(
            decision="retain",
            holds=holds,
            scope="offline",
            production=False,
            live_search=False,
            manifest=fingerprint(manifest),
            versions=versions,
            prices=prices,
            reviews=reviews,
            skipped=skipped,
            seeds=used,
            remaining=max_units - used,
            complete=complete,
            selected=[],
        )
        journal.finish(report)
        return dict(
            decision="retain",
            holds=holds,
            seeds=used,
            comparisons=len(reviews),
            live_search=False,
            production=False,
        )
