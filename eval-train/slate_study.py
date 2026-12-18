"""Frozen head-to-head development ranking. Does not open any holdout or dispatch."""

import argparse
import json
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from math import log, log1p
from pathlib import Path
import sys
from promotion.common import digest, read, write, fingerprint
from rrsi import qualification
from slate import PRIMARY, STRESS, POLICIES, SLOTS, Slate, inputs

PHASES = ("compare", "replicate")
SIZES = (3000, 6000)
STRESS_N = 1000
CONTRASTS = {
    "broad": [("progressive", p) for p in ("leaders", "wide", "unmatched")],
    "narrow": [("focused", "progressive")],
    "wrong_scope": [("focused", "progressive")],
    "price": [("price", "progressive")],
    "decoys": [("price", "progressive")],
}
CLAIMS = 4 * 2 * 2 * sum(map(len, CONTRASTS.values()))


def schedule(phase):
    ix = PHASES.index(phase)
    result = {}
    for i, g in enumerate(("triples", "draws", "conditional", "uncensored")):
        cases = (
            PRIMARY + STRESS
            if i < 2
            else ("broad", "narrow", "price", "wrong_scope", "null")
        )
        for j, case in enumerate(cases):
            result[g + "/" + case] = [
                61000000 + 10000000 * ix + 1000000 * i + 10000 * j,
                SIZES[ix] if i < 2 and case in PRIMARY else STRESS_N,
            ]
    return result


def manifest(audit):
    root = Path(__file__).resolve().parent
    keys = (
        "slate.py",
        "slate_study.py",
        "guide/slate.md",
        "rrsi/branches.py",
        "rrsi/discovery.py",
        "rrsi/validation_receipts.py",
        "rrsi/luna_branches.py",
        "rrsi/validation_policy.py",
        "promotion/common.py",
    )
    return dict(
        study="luna-slate-2",
        authority=False,
        python=sys.version,
        inputs=audit,
        evaluator=qualification.version(),
        sources={p: digest(root / p) for p in keys},
        policies=list(POLICIES),
        claims=CLAIMS,
        schedules={p: schedule(p) for p in PHASES},
    )


def upper(x, n):
    if type(x) is not int or not 0 <= x <= n or n < 1:
        raise ValueError("bad count")
    if x == n:
        return 1.0
    a = lo = x / n
    hi = 1.0
    for _ in range(48):
        m = (lo + hi) / 2
        kl = (x * log(a / m) if x else 0) + (n - x) * (log1p(-a) - log1p(-m))
        if kl > log(CLAIMS / 0.05):
            hi = m
        else:
            lo = m
    return hi


def interval(win, loss, n):
    if win + loss > n:
        raise ValueError("overlapping wins and losses")
    return dict(
        delta=(win - loss) / n,
        lower=1 - upper(n - win, n) - upper(loss, n),
        upper=upper(win, n) + upper(n - loss, n) - 1,
    )


def empty(key):
    return dict(
        shared=Counter(),
        n=0,
        totals={p: Counter() for p in POLICIES},
        contrasts={
            a + "/" + b: Counter() for a, b in CONTRASTS.get(key.split("/")[1], ())
        },
    )


def batch(args):
    key, pool, cap, start, n = args
    gen, case = key.split("/")
    out = empty(key)
    out["n"] = n
    for seed in range(start, start + n):
        trial = Slate(pool, cap, case, gen, seed)
        out["shared"].update(trial.root)
        scores = {p: trial.select(p) for p in POLICIES}
        for p, score in scores.items():
            score["tokens"] += 0
            score["slots"] += 0
            out["totals"][p].update(score)
        for pair, v in out["contrasts"].items():
            a, b = pair.split("/")
            lhs, rhs = scores[a], scores[b]
            diff = lhs["selected"] - rhs["selected"]
            v.update(
                win=int(diff > 0),
                loss=int(diff < 0),
                token_delta=lhs["tokens"] - rhs["tokens"],
            )
    return key, out


def compute(pools, phase):
    jobs = []
    out = {}
    for key, (start, n) in schedule(phase).items():
        pool, cap = pools[key.split("/")[0]]
        out[key] = empty(key)
        for d in range(0, n, 50):
            jobs.append((key, pool, cap, start + d, min(50, n - d)))
    with ProcessPoolExecutor(max_workers=8) as pool:
        for i, (key, part) in enumerate(pool.map(batch, jobs), 1):
            row = out[key]
            row["n"] += part["n"]
            row["shared"].update(part["shared"])
            for field in ("totals", "contrasts"):
                for p, values in part[field].items():
                    row[field][p].update(values)
            if i % 100 == 0:
                print(f"{phase} {i}/{len(jobs)}", file=sys.stderr, flush=True)
    return out


def checks(data, phase, audit):
    summary = {}
    if set(data) != set(schedule(phase)):
        raise ValueError("missing scenario")
    for key, (_, n) in schedule(phase).items():
        gen, case = key.split("/")
        cap = audit["old_cap" if gen in ("triples", "draws") else "new_cap"]
        row = data[key]
        if (
            row["n"] != n
            or row["shared"]["slots"] != n * 72
            or set(row["totals"]) != set(POLICIES)
            or row["contrasts"].keys() != empty(key)["contrasts"].keys()
        ):
            raise ValueError("assignment mismatch")
        for v in row["totals"].values():
            if (
                not 0 <= v["tokens"] <= cap * n
                or not 0 <= v["slots"] <= SLOTS * n
                or v["selected"] + v["wrong_id"] + v["fallback"] != n
                or not 0
                <= v["selected"]
                <= v["target_validated"]
                <= v["target_recheck"]
                <= v["target_screen"]
                <= n
                or (case in ("invalid", "protected") and v["fallback"] != n)
            ):
                raise ValueError("invalid accounting")
        for pair, v in row["contrasts"].items():
            a, b = [row["totals"][q] for q in pair.split("/")]
            if (
                a["selected"] - b["selected"] != v["win"] - v["loss"]
                or a["tokens"] - b["tokens"] != v["token_delta"]
            ):
                raise ValueError("paired outcomes differ")
            if gen in ("triples", "draws"):
                summary[key + "/" + pair] = dict(
                    **interval(v["win"], v["loss"], n),
                    extra_tokens=v["token_delta"] / n,
                )
    return summary


def run(phase, protocol, inventory, out):
    pools, audit = inputs(protocol, inventory)
    design = manifest(audit)
    stamp = fingerprint(design)
    lock = out / "design.json"
    if phase == "freeze":
        out.mkdir(mode=0o700, parents=True)
        write(lock, design)
        return dict(stamp=stamp, caps=[audit["old_cap"], audit["new_cap"]])
    if phase not in (*PHASES, "verify") or read(lock) != design:
        raise ValueError("unmatched design")
    parent = None
    for p in PHASES:
        f = out / (p + ".json")
        seal = out / (p + ".sha256.json")
        if phase == p:
            if f.exists() or seal.exists():
                raise ValueError("sealed phase")
            rows = compute(pools, p)
            summary = checks(rows, p, audit)
            if manifest(audit) != design or read(lock) != design:
                raise ValueError("design drift")
            write(
                f,
                dict(
                    stamp=stamp,
                    phase=p,
                    parent=parent,
                    results=rows,
                    summary=summary,
                    authority=False,
                ),
            )
            write(seal, digest(f))
        if read(seal) != digest(f):
            raise ValueError("result changed")
        data = read(f)
        if (
            data["stamp"] != stamp
            or data["parent"] != parent
            or data["phase"] != p
            or data["authority"] is not False
            or data["summary"] != checks(data["results"], p, audit)
        ):
            raise ValueError("unverified result")
        parent = digest(f)
        if phase == p:
            break
    return dict(
        stamp=stamp,
        result=parent,
        phase=phase,
        summary=data["summary"],
        authority=False,
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("phase", choices=("freeze", *PHASES, "verify"))
    for key in ("protocol", "inventory", "out"):
        parser.add_argument(key, type=Path)
    print(json.dumps(run(**vars(parser.parse_args()))))
