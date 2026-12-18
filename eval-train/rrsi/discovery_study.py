"""Isolated candidate discovery study, including independent replication."""

from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from math import log, log1p
from pathlib import Path
import sys
from promotion.common import read, write, digest, fingerprint
from . import qualification
from .discovery import BLOCKS, PROFILES, CAPS, Discovery, guard_price
from .validation_receipts import load, GENERATORS

PRIMARY = (
    "five",
    "save10",
    "null",
    "localized_saved",
    "cascade",
    "intermittent",
    "cluster",
)
STRESS = (
    "one_good",
    "raw",
    "harm",
    "overfit",
    "protected",
    "unstable",
    "invalid",
    "expensive",
    "drift",
    "localized",
)
POLICIES = ("strict", "repeat-late", "validation-only", *PROFILES)
PHASES = ("compare", "replicate")
# One bound per primary rate. Extra two-sided paired lower and upper comparisons
# for nomination and sparse ranking, both generators, phases and directions.
CLAIMS = len(PHASES) * len(GENERATORS) * (len(PRIMARY) * len(POLICIES) + 2 * 4)
SIZE = {"compare": 2000, "replicate": 5000}
N_STRESS = 1000


def schedule(phase):
    start = 10000000 + PHASES.index(phase) * 10000000
    return {
        f"{g}/{case}": [
            start + i * 1000000 + j * 10000,
            SIZE[phase] if case in PRIMARY else N_STRESS,
        ]
        for i, g in enumerate(GENERATORS)
        for j, case in enumerate(PRIMARY + STRESS)
    }


def bound(x, n, upper):
    """Invert the one-sided binomial Chernoff inequality, rounding outward."""
    if type(x) is not int or type(n) is not int or not 0 <= x <= n or not n:
        raise ValueError("invalid search count")
    if not upper:
        return max(0, 1 - bound(n - x, n, True))
    if x == n:
        return 1.0
    a = x / n
    lo, hi = a, 1.0
    limit = log(CLAIMS / 0.05)
    for _ in range(48):
        m = (lo + hi) / 2
        divergence = (x * log(a / m) if x else 0) + (n - x) * (log1p(-a) - log1p(-m))
        if divergence > limit:
            hi = m
        else:
            lo = m
    return hi


def batch(args):
    pool, key, start, n = args
    generator, case = key.split("/")
    prices = [guard_price(pool, m) for _, m in BLOCKS]
    totals = {p: Counter() for p in POLICIES}
    shared = Counter()
    paired = Counter()
    for seed in range(start, start + n):
        w = Discovery(pool, case, seed, generator)
        tolerance = w.calibrate()
        shared.update(w.root_bill)
        r = {p: w.control(p, tolerance) for p in POLICIES[:2]}
        r["validation-only"] = w.run(tolerance, False, prices)[-1]
        r.update(zip(PROFILES, w.run(tolerance, True, prices), strict=True))
        for p, v in r.items():
            # Explicit zeros keep missing reports distinguishable from empty counts.
            for field in (
                "nominated",
                "unsafe",
                "useful",
                "selected_good",
                "locked",
                "slots",
                "signal",
                "interrupted",
            ):
                v[field] += 0
            totals[p].update(v)
        for label, field, other in (
            ("discovery", "useful", "repeat-late"),
            ("ranking", "selected_good", "validation-only"),
        ):
            a, c = r["full"][field], r[other][field]
            paired[label + "_win"] += int(a > c)
            paired[label + "_loss"] += int(a < c)
    return key, shared, totals, paired


def summarize(results):
    summary = {}
    for p in POLICIES:
        lower = []
        saved = []
        risk = []
        for gen in GENERATORS:
            for case in PRIMARY:
                row = results[gen + "/" + case]
                r = row["policies"][p]
                if case in ("five", "save10"):
                    (lower if case == "five" else saved).append(
                        bound(r["useful"], row["n"], False)
                    )
                else:
                    risk.append(bound(r["unsafe"], row["n"], True))
        summary[p] = dict(
            neutral_lower=min(lower),
            savings_lower=min(saved),
            risk_upper=max(risk),
            meets_primary=min(lower) >= 0.8 and max(risk) <= 0.05,
        )
    for case, label in (("five", "discovery"), ("one_good", "ranking")):
        for gen in GENERATORS:
            row = results[gen + "/" + case]
            a = row["paired"][label + "_win"]
            c = row["paired"][label + "_loss"]
            n = row["n"]
            summary[gen + "/" + label] = dict(
                delta=(a - c) / n,
                lower=bound(a, n, False) - bound(c, n, True),
                upper=bound(a, n, True) - bound(c, n, False),
            )
    return summary


def compute(pool, phase):
    results = {}
    jobs = []
    for key, (start, n) in schedule(phase).items():
        results[key] = dict(
            n=n,
            shared=Counter(),
            paired=Counter(),
            policies={p: Counter() for p in POLICIES},
        )
        for i in range(0, n, 50):
            jobs.append((pool, key, start + i, min(50, n - i)))
    with ProcessPoolExecutor(max_workers=8) as workers:
        for i, (key, shared, counts, paired) in enumerate(workers.map(batch, jobs), 1):
            row = results[key]
            row["shared"].update(shared)
            row["paired"].update(paired)
            for name, count in counts.items():
                row["policies"][name].update(count)
            if i % 100 == 0:
                print(f"{phase} {i}/{len(jobs)}", file=sys.stderr, flush=True)
    return results


def design(audit):
    root = Path(__file__).resolve().parents[1]
    files = [
        "rrsi/" + x + ".py"
        for x in (
            "discovery",
            "discovery_study",
            "branches",
            "validation_policy",
            "validation_receipts",
            "luna_branches",
            "__main__",
        )
    ]
    files += ["guide/rrsi-discovery.md", "promotion/common.py"]
    return dict(
        id="luna-discovery-1",
        audit=audit,
        controller=qualification.version(),
        sources={p: digest(root / p) for p in files},
        python=sys.version,
        claims=CLAIMS,
        schedules={p: schedule(p) for p in PHASES},
        policies=list(POLICIES),
        caps=list(CAPS),
        blocks=[list(x) for x in BLOCKS],
        authority=False,
    )


def check(record, phase, stamp, parent):
    results = record["results"]
    if (
        record["phase"] != phase
        or record["manifest"] != stamp
        or record["parent"] != parent
        or set(results) != set(schedule(phase))
        or record["decision"] != "retain"
        or record["production"] is not False
        or record["live_search"] is not False
    ):
        raise ValueError("phase binding mismatch")
    for key, (_, n) in schedule(phase).items():
        row = results[key]
        totals = row["policies"]
        if (
            row["n"] != n
            or row["shared"]["slots"] != 72 * n
            or set(totals) != set(POLICIES)
        ):
            raise ValueError("incomplete search evidence")
        for name, r in totals.items():
            cap = (
                CAPS[PROFILES.index(name)]
                if name in PROFILES
                else CAPS[-1] if name == "validation-only" else 3015
            )
            if (
                not 0 <= r["slots"] <= cap * n
                or not 0 <= r["useful"] <= r["nominated"] <= r["signal"] <= n
                or not 0 <= r["unsafe"] <= n
                or r["useful"] + r["unsafe"] != r["nominated"]
                or (key.endswith("/invalid") and r["interrupted"] != n)
                or (key.endswith("/protected") and r["nominated"])
                or (name in PROFILES and key.endswith("/unstable") and r["nominated"])
            ):
                raise ValueError("invalid screening outcome")
        for label, field, p in (
            ("discovery", "useful", "repeat-late"),
            ("ranking", "selected_good", "validation-only"),
        ):
            if (
                totals["full"][field] - totals[p][field]
                != row["paired"][label + "_win"] - row["paired"][label + "_loss"]
            ):
                raise ValueError("unmatched outcomes")
    if record["summary"] != summarize(results):
        raise ValueError("changed bounds")


def run(phase, protocol, inventory, out):
    pool, audit = load(protocol, inventory)
    ledger = read(Path(read(protocol)["inputs"]["ledger"]))
    rows = [r for r in ledger if r["arm"] == "new" and r["status"] != "unrun"]
    audit["adapter_feasibility"] = dict(
        n=len(rows),
        over=sum(x["tokens"] > 200000 for x in rows),
        missing=sum(x["status"] == "missing_edit" for x in rows),
    )
    manifest = design(audit)
    stamp = fingerprint(manifest)
    lock = out / "design.json"
    if phase == "freeze":
        out.mkdir(mode=0o700, parents=True)
        write(lock, manifest)
        return dict(
            manifest=stamp, audit=audit["adapter_feasibility"], live_search=False
        )
    if phase not in (*PHASES, "verify") or read(lock) != manifest:
        raise ValueError("design mismatch")
    parent = None
    for name in PHASES:
        file = out / (name + ".json")
        seal = out / (name + ".sha256.json")
        if phase == name:
            if file.exists() or seal.exists():
                raise ValueError("sealed phase")
            results = compute(pool, name)
            data = dict(
                manifest=stamp,
                parent=parent,
                phase=name,
                results=results,
                summary=summarize(results),
                live_search=False,
                production=False,
                decision="retain",
            )
            check(data, name, stamp, parent)
            if manifest != design(audit) or read(lock) != manifest:
                raise ValueError("study drift")
            write(file, data)
            write(seal, digest(file))
        if read(seal) != digest(file):
            raise ValueError("result drift")
        data = read(file)
        check(data, name, stamp, parent)
        parent = digest(file)
        if phase == name:
            break
    return dict(
        manifest=stamp,
        result=parent,
        phase=phase,
        summary=data["summary"],
        live_search=False,
        production=False,
        decision="retain",
    )
