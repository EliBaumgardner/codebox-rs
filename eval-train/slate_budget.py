"""Follow-up on fixed-block affordability. The larger budget is diagnostic only."""

import argparse
import json
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
from promotion.common import read, write, fingerprint, digest
import slate_study as prior
from slate import Slate, SLOTS, CAP, inputs, NAMES, order
from rrsi import branches

PHASES = ("compare", "replicate")
SIZES = (2000, 5000)
N = 1000
PAIRS = (
    ("progressive", "leaders"),
    ("free_progressive", "free_leaders"),
    ("reserve", "progressive"),
    ("reserve", "wide"),
)
POLICIES = (
    "leaders",
    "wide",
    "progressive",
    "reserve",
    "free_leaders",
    "free_wide",
    "free_progressive",
)


class Reserve(Slate):
    def race(self):
        if not self.reserve:
            return super().race()
        active = list(NAMES)
        costs = Counter()
        for stage, keep in (("screen", 2), ("validation", 1)):
            if stage == "validation":
                self.seen["validated"] = tuple(active)
            scores = self.block(stage, 24, [branches.ROOT] + active)
            base = scores[branches.ROOT]
            eligible = []
            for name in active:
                x = scores[name]
                gain = sum(branches.delta(base, x))
                if x.protected < base.protected or (
                    gain <= 0
                    if stage == "validation"
                    else gain < -self.tolerance * 72 - 1e-9
                ):
                    continue
                self.gains[name] += gain
                costs[name] += x.tokens
                eligible.append(name)
            active = order(eligible, self.gains, costs, False)[:keep]
            self.seen[stage] = tuple(active)
            if stage == "screen":
                self.seen["recheck"] = tuple(active)
            if not active:
                return branches.ROOT
        return active[0]

    def run(self, policy, cap):
        if policy not in POLICIES:
            raise ValueError("unknown policy")
        self.reserve = policy == "reserve"
        self.cap = CAP * SLOTS if policy.startswith("free_") else cap
        r = self.select("wide" if self.reserve else policy.removeprefix("free_"))
        if self.reserve and r["slots"] > 900:
            raise ValueError("reserve failed")
        return r


def schedule(phase):
    j = PHASES.index(phase)
    return {
        f"{g}/{c}": [
            131000000 + j * 10000000 + i * 1000000 + k * 10000,
            SIZES[j] if c == "broad" and i < 2 else N,
        ]
        for i, g in enumerate(("triples", "draws", "conditional", "uncensored"))
        for k, c in enumerate(
            ("broad", "narrow", "null", "hidden", "small") if i < 2 else ("broad",)
        )
    }


def empty():
    return {p: Counter() for p in (*POLICIES, *("/".join(pair) for pair in PAIRS))}


def batch(job):
    key, start, n, pool, cap = job
    gen, case = key.split("/")
    out = empty()
    for seed in range(start, start + n):
        w = Reserve(pool, cap, case, gen, seed)
        scores = {p: w.run(p, cap) for p in POLICIES}
        for p, s in scores.items():
            s["slots"] += 0
            s["tokens"] += 0
            if p.startswith("free_"):
                ref = scores[p[5:]]
                if (
                    s["budget"]
                    or (
                        not ref["budget"]
                        and any(
                            s[k] != ref[k]
                            for k in (
                                "slots",
                                "tokens",
                                "calls",
                                "selected",
                                "fallback",
                                "wrong_id",
                            )
                        )
                    )
                    or s["selected"] < ref["selected"]
                ):
                    raise ValueError("counterfactual changed a finished decision")
            out[p].update(s)
        for a, b in PAIRS:
            delta = scores[a]["selected"] - scores[b]["selected"]
            out[a + "/" + b].update(win=int(delta > 0), loss=int(delta < 0))
    return key, out


def summarize(results, phase, audit):
    summary = {}
    if results.keys() != schedule(phase).keys():
        raise ValueError("incomplete comparison")
    for key, (_, n) in schedule(phase).items():
        row = results[key]
        if row.keys() != empty().keys():
            raise ValueError("missing rule")
        for p in POLICIES:
            r = row[p]
            cap = audit[
                "old_cap" if key.split("/")[0] in ("draws", "triples") else "new_cap"
            ]
            if p.startswith("free_"):
                cap = CAP * SLOTS
            if (
                r["fallback"] + r["selected"] + r["wrong_id"] != n
                or not 0 <= r["tokens"] <= cap * n
                or r["slots"] > n * (900 if p == "reserve" else SLOTS)
            ):
                raise ValueError("bad charges")
        for a, b in PAIRS:
            pair = a + "/" + b
            c = row[pair]
            if c["win"] - c["loss"] != row[a]["selected"] - row[b]["selected"]:
                raise ValueError("paired count mismatch")
            if key in ("triples/broad", "draws/broad"):
                summary[key + "/" + pair] = prior.interval(c["win"], c["loss"], n)
    return summary


def compute(phase, pools):
    jobs = []
    output = {}
    for key, (start, n) in schedule(phase).items():
        output[key] = empty()
        for j in range(0, n, 50):
            jobs.append((key, start + j, min(n - j, 50), *pools[key.split("/")[0]]))
    with ProcessPoolExecutor(max_workers=8) as workers:
        for key, stats in workers.map(batch, jobs):
            for p, v in stats.items():
                output[key][p].update(v)
    return output


def run(phase, protocol, inventory, parent, out):
    parent_result = prior.run("verify", protocol, inventory, parent)
    pools, audit = inputs(protocol, inventory)
    root = Path(__file__).resolve().parent
    design = dict(
        id="slate-budget-1",
        parent=parent_result["result"],
        prior=parent_result["stamp"],
        rules=list(POLICIES),
        sources={
            p: digest(root / p) for p in ("guide/slate-budget.md", "slate_budget.py")
        },
        schedules={p: schedule(p) for p in PHASES},
        authority=False,
    )
    stamp = fingerprint(design)
    if phase == "freeze":
        out.mkdir(mode=0o700, parents=True)
        write(out / "design.json", design)
        return dict(stamp=stamp)
    if read(out / "design.json") != design or phase not in (*PHASES, "verify"):
        raise ValueError("study drift")
    last = design["parent"]
    for p in PHASES:
        f = out / (p + ".json")
        seal = out / (p + ".sha256.json")
        if p == phase:
            if f.exists() or seal.exists():
                raise ValueError("sealed")
            results = compute(phase, pools)
            write(
                f,
                dict(
                    phase=p,
                    stamp=stamp,
                    parent=last,
                    results=results,
                    summary=summarize(results, p, audit),
                    authority=False,
                ),
            )
            write(seal, digest(f))
        if read(seal) != digest(f):
            raise ValueError("seal changed")
        r = read(f)
        if (
            r["phase"] != p
            or r["stamp"] != stamp
            or r["parent"] != last
            or r["authority"] is not False
            or r["summary"] != summarize(r["results"], p, audit)
        ):
            raise ValueError("evidence drift")
        last = digest(f)
        if p == phase:
            break
    return dict(
        phase=phase, stamp=stamp, result=last, summary=r["summary"], authority=False
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("phase", choices=("freeze", *PHASES, "verify"))
    for k in ("protocol", "inventory", "parent", "out"):
        parser.add_argument(k, type=Path)
    print(json.dumps(run(**vars(parser.parse_args()))))
