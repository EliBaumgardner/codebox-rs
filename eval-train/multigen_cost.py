"""Reconcile saved RRSI work. No simulator draws, model calls or parent changes."""

from collections import Counter
from pathlib import Path
import argparse
import gzip
import json
from math import isfinite

from promotion.common import digest, read, write
from paired.rule import PLANNING_GAIN


def next_check(*, floor_failed, pair=None, allow_followup=False, alpha):
    """Only negative exits. A continuing comparison still needs every protection."""
    if not 0 < alpha <= 0.05:
        raise ValueError("unpriced decision")
    if floor_failed:
        return "stop_common"
    if pair is None:
        return "compare_pair"
    gain, probability, expensive = pair
    if not isfinite(gain) or not -1 <= gain <= 1 or not 0 <= probability <= 1:
        raise ValueError("invalid paired evidence")
    if expensive:
        return "stop_price"
    if gain >= PLANNING_GAIN and probability <= alpha:
        return "complete"
    # Deliberately conservative. A follow-up also needs a non-declining
    # common score, which the compact historical record does not expose.
    return "complete" if allow_followup and gain > 0 else "stop_quality"


def account(record, design, h, alpha, recursive):
    usage = record["usage"]
    rounds = record["rounds"]
    if len(rounds) != h or record["stopped"]:
        raise ValueError("incomplete search cannot supply a savings estimate")
    n = design["primary"] * 3
    b = design["recheck"] * 3
    common = 12 * (design["common"] + 1)
    result = Counter(
        attempts=usage["trials"],
        tokens=usage["tokens"],
        calls=usage["calls"],
        common=h * common,
        pair=2 * h * n,
        original=h * n,
        recheck=3 * h * b,
    )
    result["final"] = usage["trials"] - h * (common + 3 * n + 3 * b)
    if result["final"] < 0:
        raise ValueError("assignment totals disagree")
    for i, r in enumerate(rounds):
        # These are the only two reason codes observable at these stages.
        # Do not consult final eligibility or later outcomes when scheduling.
        decision = next_check(
            floor_failed="historical floor" in r["reasons"],
            pair=(r["gain"], r["p"], "price" in r["reasons"]),
            allow_followup=recursive and r["base"] == r["parent"] and i + 1 < h,
            alpha=alpha / (4 * h),
        )
        result[decision] += 1
        if decision != "complete":
            if r["accepted"] or r["provisional"]:
                raise ValueError("would discard a recorded transition")
            result["avoidable"] += 3 * (n + b) if decision == "stop_common" else n + 3 * b
        result["accepted"] += r["accepted"]
        result["provisional"] += r["provisional"]
    return result


def audit(root, manifest, plan):
    report = read(root / "results.json")
    if not (report["plan"] == read(root / "plan.json") == read(plan)):
        raise ValueError("duration plan mismatch")
    spec = read(manifest)
    if digest(manifest) != report["plan"]["schedule"] or spec["version"] != "multigen-offline-v1":
        raise ValueError("schedule mismatch")
    design = spec["designs"][2]
    if (design["common"], design["primary"], design["recheck"], design["check"]) != (
        6,
        72,
        12,
        "weakest",
    ):
        raise ValueError("unrecognized reference design")
    out = {}
    seen = set()
    for block in report["rows"]:
        h = block["horizon"]
        start = block["start"]
        key = f"{h}/{block['case']}/{block['generator']}"
        path = root / f"{start}.jsonl.gz"
        if key in out or digest(path) != block["raw_digest"]:
            raise ValueError("duplicate or damaged trace")
        totals = {
            k: Counter() for k in ("immediate_recursive", "followup_recursive", "followup_fixed")
        }
        with gzip.open(path, "rt") as stream:
            for expected, line in zip(range(start, start + block["n"]), stream, strict=True):
                sample = json.loads(line)
                if sample["seed"] != expected or expected in seen:
                    raise ValueError("seed mismatch")
                seen.add(expected)
                for lane, tally in totals.items():
                    record = sample["lanes"][lane]
                    tally.update(
                        account(record, design, h, spec["alpha"], lane == "followup_recursive")
                    )
        for lane, tally in totals.items():
            ref = block["lanes"][lane]
            for name, source in (("tokens", "tokens"), ("attempts", "trials"), ("calls", "calls")):
                if tally[name] != ref["usage"][source]:
                    raise ValueError("receipt total mismatch")
            if tally["accepted"] != ref["counts"].get("accepted", 0) or tally["provisional"] != ref[
                "counts"
            ].get("explored", 0):
                raise ValueError("transition mismatch")
        out[key] = dict(n=block["n"], lanes=totals)
    expected = {
        f"{h}/{case}/{g}"
        for h in report["plan"]["horizons"]
        for case in report["plan"]["cases"]
        for g in report["plan"]["generators"]
    }
    if set(out) != expected or any(v["n"] != report["plan"]["seeds"] for v in out.values()):
        raise ValueError("incomplete duration record")
    return dict(
        scope="retrospective assignment accounting",
        live_search=False,
        production=False,
        source=digest(root / "results.json"),
        code=digest(Path(__file__)),
        matched_seeds=len(seen),
        blocks=out,
    )


def summarize(report, h, case="mixed", lane="followup_recursive"):
    counts = Counter()
    n = 0
    for g in ("triples", "draws"):
        block = report["blocks"][f"{h}/{case}/{g}"]
        counts.update(block["lanes"][lane])
        n += block["n"]
    return dict(
        n=n,
        average={k: v / n for k, v in counts.items()},
        fraction=counts["avoidable"] / counts["attempts"],
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("duration", "manifest", "plan", "out"):
        parser.add_argument(key, type=Path)
    args = parser.parse_args()
    report = audit(args.duration, args.manifest, args.plan)
    write(args.out, report)
    for h in (25, 100):
        print(h, summarize(report, h))
