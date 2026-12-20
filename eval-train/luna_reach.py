"""Record a Luna recheck parent on the exposed panel for a single reach decision.

Run freeze on the evaluator with the Mac host identity on stdin, then record
through luna.cli_host. Each reservation is single-use. Never install a binary.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
import sys

from eval_suite import campaign, workers
from luna import cli_host, cli_study, protocol
from luna.__main__ import verified_controls
from rrsi import transport
import reach
import callrecord


def freeze(panel, binary, snapshot, out):
    base = campaign.read(panel / "plan.json")
    verified_controls(panel, base)
    raw = protocol.freeze(Path(base["root"]), binary, base["image"], base["seed"], base["jobs"])
    protocol.check_frozen(raw)
    builds = campaign.read(snapshot)["builds"]
    info = json.load(sys.stdin)
    if (raw["panel_hash"] != base["panel_hash"] or info["host_sha256"] != cli_host.host_digest()
            or info["repair_profile"] != "recheck" or workers.digest(cli_study.LINK_POLICY) != cli_study.LINK_SHA256
            or any(builds[k]["sha256"] != raw["binary"]["sha256"] for k in ("H0", "rebuild"))):
        raise ValueError("unverified root, workload or host")
    plan = cli_study.cli_plan(raw, info)
    order = [x["task"] for x in raw["schedule"] if x["block"] == 0 and x["arm"] == "A"]
    if len(set(order)) != len(raw["tasks"]) or len(order) != len(raw["tasks"]):
        raise ValueError("bad assignment list")
    build = dict(raw["binary"], args=["--turn-profile", "/worker/link.toml"],
                 mounts=[[str(cli_study.LINK_POLICY), "/worker/link.toml"]], mount_sha256=[cli_study.LINK_SHA256])
    plan.update(observer=workers.digest(Path(callrecord.__file__)), scope="single exposed rule, current source, no release", call_limit=6,
                schedule=[dict(task=n, key=n + ".0.A", arm="A", block=0) for n in order],
                reach=dict(build=build), token_cap=reach.CAP, source=builds["H0"]["source"],
                transport_digest=transport.version(), runner=workers.digest(Path(reach.__file__)))
    out.mkdir(mode=0o700)
    campaign.write(out / "plan.json", plan)
    print(campaign.fingerprint(plan))


def record(out, lock, limit, jobs, count):
    plan = campaign.read(out / "plan.json")
    host = cli_study.Broker()
    if (plan.get("observer") != workers.digest(Path(callrecord.__file__)) or lock != campaign.fingerprint(plan) or host.info != plan["cli"]
            or plan["transport_digest"] != transport.version() or workers.digest(Path(reach.__file__)) != plan["runner"]
            or workers.digest(Path(plan["binary"]["binary"])) != plan["binary"]["sha256"]
            or workers.digest(cli_study.LINK_POLICY) != cli_study.LINK_SHA256):
        raise ValueError("changed inputs")
    tasks = {t["id"]: t for t in plan["tasks"]}
    slots = plan["schedule"]
    saved = out / "receipts"
    saved.mkdir(exist_ok=True)
    rows = {}
    remaining = []
    for slot in slots:
        key = slot["key"]
        path = saved / (key + ".json")
        if path.is_file():
            row = campaign.read(path)
            if row["lock"] != lock or row["error"] or row["status"] not in reach.USABLE:
                raise ValueError("unresolved reservation " + key)
            rows[key] = row
        elif (out / "trials" / key).exists():
            raise ValueError("interrupted reservation " + key)
        else:
            remaining.append(slot)
    purse = reach.Purse(limit - sum(r["tokens"] for r in rows.values()))
    build = dict(plan["reach"]["build"], keep_requests=True, record=True, free_close=True)

    def attempt(slot):
        key = slot["key"]
        row = reach.one(plan, tasks[slot["task"]], dict(slot, status=None), out, [], build, out,
                        live=host, purse=purse)
        row.update(slot, lock=lock)
        campaign.write(saved / (key + ".json"), row)
        cli_study.send(dict(progress=[key, row["status"], row["calls"], row["tokens"], row["free"], row["error"]]))
        if row["error"] or row["status"] not in reach.USABLE or not row["tokens"]:
            raise ValueError("incomplete attempt " + key)
        return row

    todo = remaining[:count]
    with ThreadPoolExecutor(jobs) as pool:
        for i in range(0, len(todo), jobs):
            batch = todo[i:i + jobs]
            if purse.used + reach.CAP * len(batch) > purse.limit:
                raise ValueError("insufficient remaining reservation")
            for row in pool.map(attempt, batch):
                rows[row["key"]] = row
            if sum(rows[s["key"]]["status"] == "missing_edit" for s in batch) >= 2:
                raise ValueError("repeated missing edits")
    if len(rows) == len(slots):
        campaign.lock(out / "ledger.json", [rows[s["key"]] for s in slots])
    cli_study.send(dict(progress=dict(recorded=len(rows), tokens=sum(r["tokens"] for r in rows.values()))))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    cmd = parser.add_subparsers(dest="action", required=True)
    p = cmd.add_parser("freeze")
    for name in ("panel", "binary", "snapshot", "out"):
        p.add_argument(name, type=Path)
    p = cmd.add_parser("record")
    p.add_argument("out", type=Path)
    p.add_argument("lock")
    p.add_argument("limit", type=int)
    p.add_argument("--jobs", type=int, default=4)
    p.add_argument("--count", type=int, default=48)
    a = parser.parse_args()
    if a.action == "freeze":
        freeze(a.panel, a.binary, a.snapshot, a.out)
    else:
        record(a.out, a.lock, a.limit, a.jobs, a.count)
