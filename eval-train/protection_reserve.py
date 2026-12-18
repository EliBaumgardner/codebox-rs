"""Check how many extra matched protective trials a saved search could fund.

This is an assignment bound on unmodified paths. If a vote changes, stop
and do not claim that the same descendants would have been generated.
"""

from collections import Counter
import gzip
import json
from math import ceil, log, log1p
from pathlib import Path
import sys

from multigen_cost import next_check
from promotion.common import digest, read, write


def needed(horizon, lanes, p, alpha):
    if not 0 < p < 1 or not 0 < alpha < 1 or min(horizon, lanes) < 1:
        raise ValueError("invalid protection model")
    return ceil(log(alpha / (lanes * horizon)) / log1p(-p))


def reserve(record, design, horizon, alpha, checks):
    if record["stopped"] or len(record["rounds"]) != horizon:
        raise ValueError("incomplete path")
    # Every future round retains its original allowance. No borrowing.
    allowance = design["ceiling"]
    count = Counter()
    remaining = 0
    for i, r in enumerate(record["rounds"]):
        stage = next_check(
            floor_failed="historical floor" in r["reasons"],
            pair=(r["gain"], r["p"], "price" in r["reasons"]),
            allow_followup=r["base"] == r["parent"] and i + 1 < horizon,
            alpha=alpha / (4 * horizon),
        )
        work = 12 * (design["common"] + 1)
        if stage != "stop_common":
            work += 6 * design["primary"]
        if stage == "complete":
            work += 3 * design["primary"] + 9 * design["recheck"]
        elif r["accepted"] or r["provisional"]:
            raise ValueError("lost recorded transition")
        remaining += allowance - work
        if remaining < 0:
            raise ValueError("invalid schedule")
        if r["accepted"]:
            count["decisions"] += 1
            if remaining < checks:
                count["blocked_paths"] = 1
                count["first_shortfall"] = checks - remaining
                break
            remaining -= checks
            count["funded"] += 1
    return count


def audit(archive, manifest):
    source = read(archive / "results.json")
    if digest(manifest) != source["plan"]["schedule"]:
        raise ValueError("changed schedule")
    spec = read(manifest)
    design = spec["designs"][2]
    output = {}
    for block in source["rows"]:
        if block["horizon"] != 25:
            continue
        path = archive / f"{block['start']}.jsonl.gz"
        if digest(path) != block["raw_digest"]:
            raise ValueError("trace changed")
        case = block["case"]
        with gzip.open(path, "rt") as stream:
            for i, line in enumerate(stream):
                sample = json.loads(line)
                if sample["seed"] != block["start"] + i:
                    raise ValueError("seed drift")
                record = sample["lanes"]["followup_recursive"]
                for frequency in (0.05, 0.01):
                    groups = needed(25, 4, frequency, 0.05)
                    # Triple repeats of a family contribute only one independent exposure.
                    price = groups * 2 * 3
                    label = f"{case}/{frequency}"
                    bucket = output.setdefault(
                        label,
                        dict(
                            families=groups,
                            attempts=price,
                            miss_bound=100 * (1 - frequency) ** groups,
                            healthy_hold_at_one_per_thousand=1 - (1 - 0.001) ** (2 * groups),
                            counts=Counter(),
                        ),
                    )
                    counts = bucket["counts"]
                    counts.update(reserve(record, design, 25, 0.05, price))
                    counts["paths"] += 1
                    counts["paths_with_acceptance"] += any(r["accepted"] for r in record["rounds"])
                    counts["recorded_acceptances"] += sum(r["accepted"] for r in record["rounds"])
            if i + 1 != block["n"]:
                raise ValueError("short trace")
    return dict(
        scope="necessary scheduling condition only",
        production=False,
        live_search=False,
        source=digest(archive / "results.json"),
        code=digest(Path(__file__)),
        scenarios=output,
    )


if __name__ == "__main__":
    result = audit(*map(Path, sys.argv[1:3]))
    write(Path(sys.argv[3]), result)
    for k, x in result["scenarios"].items():
        if k.startswith("mixed/"):
            print(k, x)
