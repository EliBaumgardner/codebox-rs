"""Audit fixed-action replays and compare locked historical screening conditions."""

import argparse
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

from checkpoint import PANEL, boundary, population
from luna import controller
from promotion.common import digest, files, fingerprint, read, write
from slate import AREAS, CAP, Pool, Record, Slate


def accepted(r):
    return r["status"] == "pass" and r["handoff"] == "answered"


def summarize(rows, modified):
    totals = Counter()
    changes = {}
    for key, old in rows.items():
        r = modified.get(key, old)
        totals.update(
            attempts=1,
            passes=int(r["status"] == "pass"),
            tokens=r["tokens"],
            calls=r["calls"],
            over=int(r["tokens"] > CAP),
            missing=int(not r["edits"]),
            answered=int(r["handoff"] == "answered"),
            answered_pass=int(accepted(r)),
            held=int(r["handoff"].endswith("held")),
        )
        if key in modified:
            changes[key] = dict(
                lost_pass=old["status"] == "pass" and r["status"] != "pass",
                gained_pass=old["status"] != "pass" and r["status"] == "pass",
                changed_patch=not r["same_files"],
                lost_answer=old["handoff"] == "answered" and r["handoff"] != "answered",
                lost_answered_pass=accepted(old) and not accepted(r),
                new_hold=r["handoff"].endswith("held") and old["handoff"] != "held",
                drifted_request=r["drift"] > 0,
            )
            totals.update({k: int(v) for k, v in changes[key].items()})
    return dict(totals=totals, affected=changes)


def audit(out, design, results, rows, amounts):
    changes = {"full": {}, "original": {}, **{p: {} for p in design["policies"]}}
    if rows.keys() != results.keys():
        raise ValueError("incomplete population")
    for key, row in rows.items():
        wanted = {p: boundary(amounts[key], r) for p, r in design["policies"].items()}
        expected = {p: n for p, n in wanted.items() if n < row["calls"]}
        if expected or key in ("frame_clock.1.new", "frame_clock.2.new"):
            expected["full"] = row["calls"]
        if expected.keys() != results[key].keys():
            raise ValueError("missing replay")
        for p, count in expected.items():
            dest = out / key / p
            r = results[key][p]
            live = read(dest / "replay.json")
            native = controller.completion(dest / "output.jsonl")
            if (
                r["evidence"] != fingerprint(files(dest))
                or r["calls"] != count
                or any(
                    r[k] != live[k]
                    for k in ("status", "handoff", "edits", "tokens", "calls")
                )
                or r["tokens"] != sum(amounts[key][:count])
                or r["same_files"]
                != (
                    files(dest / "submission")
                    == files(PANEL / "trials" / key / "submission")
                )
            ):
                raise ValueError("evidence drift")
            if p != "full":
                receipt = read(dest / "checkpoint.json")
                if (
                    receipt["native"] != native
                    or r["handoff"] != "checkpoint_" + native
                    or receipt["reserve"] != design["policies"][p]
                    or receipt["saved"] != files(dest / "submission")
                    or not receipt["requests"]
                ):
                    raise ValueError("checkpoint drift")
            changes[p][key] = r
    return changes


def pool(tasks, rows, strict):
    groups = {a: [] for a in AREAS}
    for t in tasks:
        family = []
        for block in range(3):
            r = rows[f"{t['id']}.{block}.new"]
            status = (
                "fail"
                if strict and r["status"] == "pass" and not accepted(r)
                else r["status"]
            )
            family.append(Record(status, r["tokens"], r["calls"], r["seconds"]))
        groups[t["area"]].append(tuple(family))
    return Pool(groups)


def simulate(job):
    k, data, cap, case, start = job
    totals = Counter()
    for seed in range(start, start + 1000):
        race = Slate(data, cap, case, "uncensored", seed)
        bill = race.select("progressive")
        totals.update(
            {
                m: bill[m]
                for m in (
                    "selected",
                    "wrong_id",
                    "fallback",
                    "root_overrun",
                    "overrun",
                    "budget",
                    "tokens",
                    "slots",
                    "calls",
                )
            }
        )
        totals.update(
            root_tokens=race.root["tokens"],
            root_calls=race.root["calls"],
            root_slots=race.root["slots"],
        )
    return k, totals


def analyse(out, lock, replays):
    design, plan, rows, amounts = population()
    results = read(out / "replays.json")
    if (
        design != read(out / "design.json")
        or fingerprint(design) != lock
        or fingerprint(results) != replays
    ):
        raise ValueError("unbound replay")
    changes = audit(out, design, results, rows, amounts)
    summary = {p: summarize(rows, d) for p, d in changes.items()}
    jobs = []
    for p in ("original", *design["policies"]):
        for endpoint in ("raw", "answered"):
            data = pool(
                plan["tasks"],
                {k: dict(r, **changes[p].get(k, {})) for k, r in rows.items()},
                endpoint == "answered",
            )
            for phase, start in (("compare", 181000000), ("replicate", 191000000)):
                for case, offset in (("broad", 0), ("null", 10000)):
                    jobs.append(
                        (
                            "/".join([phase, p, endpoint, case]),
                            data,
                            design["cap"],
                            case,
                            start + offset,
                        )
                    )
    with ProcessPoolExecutor(max_workers=4) as ex:
        counts = dict(ex.map(simulate, jobs))
    return dict(
        design=design,
        lock=lock,
        script=digest(Path(__file__)),
        replays=replays,
        summary=summary,
        comparisons=counts,
        details={k: dict(original=rows[k], **d) for k, d in results.items() if d},
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("study", type=Path)
    parser.add_argument("lock")
    parser.add_argument("replays")
    parser.add_argument("output", type=Path)
    opt = parser.parse_args()
    result = analyse(opt.study, opt.lock, opt.replays)
    if opt.output.exists():
        if read(opt.output) != result:
            raise ValueError("independent recomputation failed")
    else:
        write(opt.output, result)
    print(fingerprint(result))
