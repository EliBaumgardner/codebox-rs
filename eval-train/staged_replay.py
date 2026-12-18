"""Reconcile short-circuit decisions and token totals against complete saved paths."""

import gzip
import json
import sys
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

from promotion.common import read, write, digest
from rrsi import simulation, study, transport, qualification, winner_study


def replay(job):
    pool, spec, root, block = job
    h = block["horizon"]
    cfg = dict(
        spec["designs"][2],
        rounds=h,
        protocol=spec["version"],
        generator=block["generator"],
        **{k: spec[k] for k in ("alpha", "margin", "tolerance", "validation")},
    )
    path = root / f"{block['start']}.jsonl.gz"
    if digest(path) != block["raw_digest"]:
        raise ValueError("source trace changed")
    totals = {k: Counter() for k in block["lanes"]}
    with gzip.open(path, "rt") as stream:
        for seed, line in zip(
            range(block["start"], block["start"] + block["n"]), stream, strict=True
        ):
            sample = json.loads(line)
            if sample["seed"] != seed:
                raise ValueError("seed drift")
            after = simulation.trial(pool, dict(cfg, staged=True), block["case"], h, seed)
            for lane, t in totals.items():
                before = sample["lanes"][lane]
                current = after[lane]
                if before["stopped"] or current["stopped"]:
                    raise ValueError("interrupted path")
                for key in (
                    "first",
                    "final",
                    "observed",
                    "path",
                    "last",
                    "chosen",
                    "areas",
                    "unsafe",
                    "accumulated",
                ):
                    if current[key] != before[key]:
                        raise ValueError("different " + key)
                for old, new in zip(before["rounds"], current["rounds"], strict=True):
                    for key in ("parent", "base", "name", "accepted", "provisional"):
                        if old[key] != new[key]:
                            raise ValueError("transition drift")
                    t.update(
                        steps=1, accepted=int(old["accepted"]), provisional=int(old["provisional"])
                    )
                for k in ("calls", "tokens", "trials"):
                    x = before["usage"][k]
                    y = current["usage"][k]
                    if y > x or (lane.startswith("paired") and y != x):
                        raise ValueError("charge mismatch")
                    t.update({k: x, "staged_" + k: y})
    return dict(
        horizon=h, case=block["case"], generator=block["generator"], n=block["n"], totals=totals
    )


def run(protocol, inventory, manifest, archive, out):
    cfg = study.refinement_plan(read(manifest))
    src = read(archive / "results.json")
    if src["plan"]["schedule"] != digest(manifest) or src["plan"]["live_search"]:
        raise ValueError("historical plan changed")
    versions = dict(controller=transport.version(), qualification=qualification.version())
    pool, audit = winner_study.controls(protocol, inventory)
    jobs = [(pool, cfg, archive, b) for b in src["rows"]]
    with ProcessPoolExecutor(max_workers=7) as workers:
        results = list(workers.map(replay, jobs))
    if versions != dict(controller=transport.version(), qualification=qualification.version()):
        raise ValueError("source drift")
    write(
        out,
        dict(
            scope="offline duration replay",
            live_search=False,
            production=False,
            source=digest(archive / "results.json"),
            script=digest(Path(__file__)),
            audit=audit,
            versions=versions,
            rows=results,
        ),
    )
    print("Checked matched seeds", sum(x["n"] for x in results))
    for h in (25, 100):
        c = Counter()
        for x in results:
            if x["horizon"] == h and x["case"] == "mixed":
                c.update(x["totals"]["followup_recursive"])
        print(h, c, 1 - c["staged_tokens"] / c["tokens"])


if __name__ == "__main__":
    run(*map(Path, sys.argv[1:]))
