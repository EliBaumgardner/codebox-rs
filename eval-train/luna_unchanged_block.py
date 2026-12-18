"""One predeclared, non-search Luna Low block for the native transport.

No proposal, selection, tolerance estimate, deployment or continuation.
The earlier exposed FrameClock case is for measurement diagnostics only.
"""

import argparse
from pathlib import Path
from eval_suite import campaign
from luna.__main__ import verified_controls
from promotion.common import digest, fingerprint, read, write, files
from rrsi import readiness, transport

EXPOSED_PLAN = "067a6d75d4f3151ba8efaf635b8fe0ced162f646679983087a50597728ab21fe"
SEED = 61419003
ARMS = ("baseline", "control", "copy_a", "copy_b")
LIMITS = dict(slots=4, calls=24, seconds=960, tokens_per_slot=200000)


def freeze(panel, snapshot, binary, cli, dest):
    if digest(panel / "plan.json") != EXPOSED_PLAN:
        raise ValueError("wrong diagnostic panel")
    original = read(panel / "plan.json")
    verified_controls(panel, original)
    task = next(t for t in original["tasks"] if t["id"] == "frame_clock")
    check = read(panel / "controls/frame_clock/results.json")["controls"]
    if (
        task["split"] != "evolve"
        or any(
            not check[name]["ok"]
            for name in ("starter", "reference", "alternative", "incomplete")
        )
        or not check["incomplete"]["public"]
        or check["incomplete"]["hidden"]
    ):
        raise ValueError("exposed controls failed")
    info = read(snapshot)
    sha = digest(binary)
    if (
        info["version"] != 2
        or not info["deduplicate_reads"]
        or info["restart_reads"]
        or info["installed"] == sha
        or set(info["builds"]) != {"H0", "rebuild"}
        or any(
            b["sha256"] != sha or b["source"] != info["builds"]["H0"]["source"]
            for b in info["builds"].values()
        )
    ):
        raise ValueError("unverified root")
    base = dict(
        transport="rrsi-cli",
        cli=read(cli),
        model="gpt-6-luna",
        revision="gpt-6-luna",
        reasoning_effort="low",
        image=original["image"],
        seed=SEED,
        alpha=0.05,
        objective="quality",
        retries=0,
        token_cap=LIMITS["tokens_per_slot"],
        max_trials=4,
        timeout=240,
        repeats=1,
        tasks=[{k: task[k] for k in ("folder", "family", "editable")}],
        arms=dict(baseline=dict(binary=str(binary.resolve()))),
    )
    dest.mkdir(mode=0o700, parents=True)
    write(dest / "native.json", base)
    plan = campaign.plan_from(dest / "native.json", rrsi_root=True)
    if (
        plan["tasks"][0]["sha256"] != task["sha256"]
        or plan["image"] != original["image"]
    ):
        raise ValueError("fixture or image drift")
    plan["arms"] = dict.fromkeys(ARMS, plan["arms"]["baseline"])
    checked = readiness.controls(plan, plan["tasks"][0], dest / "scripted")
    policy = dict(
        plan=plan,
        study="native-unchanged-frame-clock-1",
        limits=LIMITS,
        snapshot=info,
        script=digest(Path(__file__)),
        controls=checked,
        artifacts=fingerprint(files(dest / "scripted")),
        question="Can an unchanged four-way block be metered and independently graded? Do realized costs tie?",
        scope="single exposed task, diagnostic only",
        search=False,
    )
    write(dest / "protocol.json", policy)
    return fingerprint(policy)


def audit(rows):
    if (
        len(rows) != 4
        or {r["arm"] for r in rows} != set(ARMS)
        or any(
            r["task"] != "frame_clock"
            or r["repeat"] != 0
            or not r["deduplicate_reads"]
            or r["status"] not in ("pass", "fail", "missing_edit")
            or type(r["tokens"]) != int
            or not 0 < r["tokens"] <= LIMITS["tokens_per_slot"]
            or r["observed_tokens"] != r["tokens"]
            or r["seconds"] <= 0
            or r["seconds"] > 240
            for r in rows
        )
        or sum(r["calls"] for r in rows) > LIMITS["calls"]
        or len({r["binary"] for r in rows}) != 1
    ):
        raise ValueError("incomplete or unverified unchanged block")
    tokens = [r["tokens"] for r in rows]
    return dict(
        statuses=[r["status"] for r in rows],
        handoffs=[r["handoff"] for r in rows],
        calls=sum(r["calls"] for r in rows),
        tokens=tokens,
        total=sum(tokens),
        cheapest_ties=tokens.count(min(tokens)),
        seconds=[r["seconds"] for r in rows],
        scope="unscored transport diagnostic",
        search=False,
        production=False,
    )


def execute(dest, key):
    policy = read(dest / "protocol.json")
    plan = policy["plan"]
    if (
        fingerprint(policy) != key
        or policy["script"] != digest(Path(__file__))
        or policy["artifacts"] != fingerprint(files(dest / "scripted"))
        or plan["transport_digest"] != transport.version()
        or any(digest(Path(a["binary"])) != a["sha256"] for a in plan["arms"].values())
        or len({a["sha256"] for a in plan["arms"].values()}) != 1
        or set(plan["arms"]) != set(ARMS)
    ):
        raise ValueError("changed protocol")
    path = dest / "trials"
    if not (dest / "summary.json").exists():
        if path.exists():
            raise ValueError("partial run, preserve for audit")
        transport.connection(plan)
        write(dest / "reserved.json", dict(protocol=key, limits=LIMITS))
        with transport.allowance(LIMITS["calls"], LIMITS["seconds"]):
            campaign._run(plan, path)
    data = campaign._run(plan, path, replay=True)
    summary = dict(audit(data), protocol=key, receipts=fingerprint(files(path)))
    campaign.lock(dest / "summary.json", summary)
    return summary


if __name__ == "__main__":
    import json

    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="op", required=True)
    create = commands.add_parser("prepare")
    for key in ("panel", "snapshot", "binary", "cli", "dest"):
        create.add_argument(key, type=Path)
    run = commands.add_parser("audit-block")
    run.add_argument("dest", type=Path)
    run.add_argument("digest")
    args = parser.parse_args()
    if args.op == "prepare":
        print(freeze(args.panel, args.snapshot, args.binary, args.cli, args.dest))
    else:
        print(json.dumps(dict(progress=execute(args.dest, args.digest))), flush=True)
