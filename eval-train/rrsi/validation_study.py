"""Locked offline comparison. This entry point never writes a readiness decision."""

from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from math import log, sqrt
from pathlib import Path
import sys
from promotion.common import digest, fingerprint, read, write
from . import branches as b, qualification
from .validation_receipts import CORE, STRESS, GENERATORS, World, load
from .validation_policy import OPTIONS, CHALLENGERS, CONTROL, evaluate

PRIMARY = "branch_recursive"
PHASES = ("compare", "replicate")
N = 10000
STRESS_N = 1000
# Both phases, both generators, all policies and four primary rates.
ENDPOINTS = len(PHASES) * len(GENERATORS) * len(OPTIONS) * len(CORE)


def schedule(phase):
    start = 810000000 + 100000000 * PHASES.index(phase)
    return {
        gen
        + "/"
        + case: [start + g * 10000000 + 100000 * j, N if case in CORE else STRESS_N]
        for g, gen in enumerate(GENERATORS)
        for j, case in enumerate(CORE + STRESS)
    }


def manifest(audit):
    base = Path(__file__).resolve().parents[1]
    sources = {
        name: digest(base / name)
        for name in (
            "rrsi/branches.py",
            "rrsi/luna_branches.py",
            "rrsi/validation_study.py",
            "rrsi/validation_policy.py",
            "rrsi/validation_receipts.py",
            "rrsi/__main__.py",
            "promotion/common.py",
            "guide/rrsi-validation.md",
        )
    }
    return dict(
        study="luna-validation-offline-1",
        sources=sources,
        python=sys.version,
        qualification=qualification.version(),
        inputs=audit,
        schedules={p: schedule(p) for p in PHASES},
        policies=list(OPTIONS),
        lanes=list(b.LANES),
        primary=PRIMARY,
        limit=b.LIMIT,
        alpha=0.05,
        detection=0.8,
        risk=0.05,
        endpoints=ENDPOINTS,
        authority=False,
    )


def batch(args):
    pool, label, start, n, policies = args
    gen, case = label.split("/")
    stats = {p: Counter() for p in policies}
    root = Counter()
    for seed in range(start, start + n):
        w = World(pool, case, seed, gen)
        tolerance = w.calibrate()
        root.update(w.root_bill)
        for p in policies:
            lanes = {lane: evaluate(w, lane, p, tolerance) for lane in b.LANES}
            r = lanes[PRIMARY]
            if p == CONTROL:
                baseline = r
            out = stats[p]
            out.update(r)
            out["nominated"] += 0
            out["useful"] += 0
            out["any_unsafe"] += any(x["unsafe"] for x in lanes.values())
            out["any_nomination"] += any(x["nominated"] for x in lanes.values())
            out["any_interruption"] += any(x["interrupted"] for x in lanes.values())
            out["only_policy"] += bool(r["nominated"] and not baseline["nominated"])
            out["only_control"] += bool(baseline["nominated"] and not r["nominated"])
            for lane, x in lanes.items():
                out[lane + "_nominations"] += x["nominated"]
                out[lane + "_unsafe"] += x["unsafe"]
                for field in ("slots", "tokens", "calls", "seconds"):
                    out["all_" + field] += x[field]
                out["max_slots"] = max(out["max_slots"], x["slots"])
            if case == "protected" and any(x["confirmed"] for x in lanes.values()):
                raise ValueError("protected veto bypassed")
            if case == "invalid" and not all(x["unsettled"] for x in lanes.values()):
                raise ValueError("lost reservation")
    return label, stats, root


def estimate(results, policies):
    summary = {}
    for p in policies:
        lower = []
        risk = []
        for gen in GENERATORS:
            for case in CORE:
                data = results[gen + "/" + case]
                n = data["n"]
                r = data["policies"][p]
                radius = sqrt(log(ENDPOINTS / 0.05) / (2 * n))
                if case == "five":
                    lower.append(max(0, r.get("useful", 0) / n - radius))
                else:
                    risk.append(min(1, r["any_unsafe"] / n + radius))
        power = min(lower)
        upper = max(risk)
        summary[p] = dict(
            power_lower=power,
            risk_upper=upper,
            clears_primary=power >= 0.80 and upper <= 0.05,
        )
    return summary


def choose(summary):
    # If none qualifies, replicate the strongest diagnostic, never relax a gate.
    return min(
        CHALLENGERS,
        key=lambda p: (
            summary[p]["risk_upper"] > 0.05,
            -summary[p]["power_lower"],
            summary[p]["risk_upper"],
            OPTIONS.index(p),
        ),
    )


def study(pool, phase, policies, stamp, parent):
    results = {}
    jobs = []
    for label, (start, n) in schedule(phase).items():
        results[label] = dict(
            n=n, root=Counter(), policies={p: Counter() for p in policies}
        )
        for i in range(0, n, 100):
            jobs.append((pool, label, start + i, min(100, n - i), policies))
    with ProcessPoolExecutor(max_workers=8) as procs:
        for i, (label, counts, root) in enumerate(procs.map(batch, jobs), 1):
            row = results[label]
            row["root"].update(root)
            for p, r in counts.items():
                prior = row["policies"][p]
                peak = max(prior["max_slots"], r.pop("max_slots"))
                prior.update(r)
                prior["max_slots"] = peak
            if i % 100 == 0:
                print(
                    f"{phase} completed {i} of {len(jobs)} batches",
                    file=sys.stderr,
                    flush=True,
                )
    summary = estimate(results, policies)
    selected = choose(summary) if phase == "compare" else policies[-1]
    return dict(
        phase=phase,
        manifest=stamp,
        parent=parent,
        selected=selected,
        summary=summary,
        results=results,
        decision="retain",
        production=False,
        live_search=False,
    )


def check(data, phase, policies, stamp, parent):
    results = data["results"]
    if (
        set(results) != set(schedule(phase))
        or data["phase"] != phase
        or data["manifest"] != stamp
        or data["parent"] != parent
        or data["decision"] != "retain"
        or data["production"]
        or data["live_search"]
    ):
        raise ValueError("wrong study binding")
    for key, (_, n) in schedule(phase).items():
        row = results[key]
        if (
            row["n"] != n
            or set(row["policies"]) != set(policies)
            or row["root"]["slots"] != 72 * n
        ):
            raise ValueError("missing searches")
        for p, values in row["policies"].items():
            v = Counter(values)
            if (
                v["max_slots"] > b.LIMIT
                or v["any_unsafe"] > v["any_nomination"]
                or not 0
                <= v["useful"]
                <= v["nominated"]
                <= v["before_alarm"]
                <= v["signal"]
                <= v["confirmed"]
                <= v["opened"]
                <= n
                or v["nominated"] != v["useful"] + v["unsafe"]
                or v["nominated"] - row["policies"][CONTROL].get("nominated", 0)
                != v["only_policy"] - v["only_control"]
                or (key.endswith("/invalid") and v["unsettled"] != n)
                or (key.endswith("/protected") and v["confirmed"])
            ):
                raise ValueError("invalid accounting")
    summary = estimate(results, policies)
    if data["summary"] != summary or data["selected"] != (
        choose(summary) if phase == "compare" else policies[-1]
    ):
        raise ValueError("selection drift")


def run(phase, protocol, inventory, out):
    pool, audit = load(protocol, inventory)
    design = manifest(audit)
    path = out / "design.json"
    if phase == "freeze":
        out.mkdir(mode=0o700, parents=True)
        write(path, design)
        return dict(manifest=fingerprint(design), live_search=False)
    if phase not in (*PHASES, "verify") or read(path) != design:
        raise ValueError("changed or missing design")
    stamp = fingerprint(design)
    policies = OPTIONS
    parent = None
    for p in PHASES:
        result = out / (p + ".json")
        seal = out / (p + ".sha256.json")
        if p == phase:
            if result.exists() or seal.exists():
                raise ValueError("completed phase is immutable")
            data = study(pool, p, policies, stamp, parent)
            check(data, p, policies, stamp, parent)
            if manifest(audit) != design or read(path) != design:
                raise ValueError("design drift during scoring")
            write(result, data)
            write(seal, digest(result))
        if read(seal) != digest(result):
            raise ValueError("changed result")
        data = read(result)
        check(data, p, policies, stamp, parent)
        parent = digest(result)
        policies = (CONTROL, data["selected"])
        if p == phase:
            break
    return dict(
        stamp=stamp,
        phase=phase,
        result=parent,
        selected=data["selected"],
        summary=data["summary"],
        decision="retain",
        production=False,
        live_search=False,
    )
