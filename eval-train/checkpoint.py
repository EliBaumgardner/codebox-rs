"""Replay signed worker actions at a budget boundary. No live broker or model access."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path

from luna import cli_host, cli_study, production, report
from promotion.common import digest, files, fingerprint, read, write
from paired import run as paired_run
from rrsi import transport
import slate

HOME = Path.home() / "runs"
PANEL = HOME / "luna-paired.bNyMYdB6/study"
PROOF = HOME / "luna-delivery.7SsXIyp4/frame-clock/plan.json"
PROTOCOL = HOME / "luna-branches.b8kk4xPS/inputs.json"
INVENTORY = HOME / "luna-cli2.9feElPeC/inventory"
NOTICE = "Evaluator budget stop. No further model work was requested. The saved workspace awaits independent verification."


class Checkpoint:
    def __init__(self, reserve, dest):
        if type(reserve) is not int or not 0 < reserve <= slate.CAP:
            raise ValueError("invalid reserve")
        self.reserve = reserve
        self.dest = dest
        self.active = False
        self.steps = []

    def stop(self, calls, spent, cap):
        if cap != slate.CAP or not 0 <= spent < cap or not 0 <= calls <= 6:
            raise ValueError("bad checkpoint accounting")
        return calls == 6 or cap - spent < self.reserve

    def finish(self, tree, request):
        if len(self.steps) >= 6:
            raise ValueError("worker did not finish")
        if not self.active:
            self.snapshot = files(tree)
            self.active = True
        self.steps.append(fingerprint(request))
        return {"answer": json.dumps(dict(text=NOTICE, tool_calls=[]))}

    def verify(self, tree, native):
        if not self.active or files(tree) != self.snapshot:
            raise ValueError("checkpoint mutated")
        write(
            self.dest / "checkpoint.json",
            dict(
                native=native,
                requests=self.steps,
                saved=self.snapshot,
                reserve=self.reserve,
                notice=NOTICE,
            ),
        )


def charges(dest, row):
    amounts = []
    for i in range(row["calls"]):
        raw = read(dest / f"cli-{i}.json")
        usage = cli_study.usage(raw)
        amounts.append(
            usage["provider_prompt_tokens"] + usage["provider_completion_tokens"]
        )
    if sum(amounts) != row["tokens"]:
        raise ValueError("unmatched charge")
    return amounts


def boundary(amounts, reserve):
    policy = Checkpoint(reserve, None)
    spent = 0
    for i, cost in enumerate(amounts):
        if spent >= slate.CAP or policy.stop(i, spent, slate.CAP):
            return i
        spent += cost
    return len(amounts)


class Script:
    def __init__(self, dest, limit):
        self.dest, self.limit = dest, limit
        self.drift = []
        self.records = [
            json.loads(s) for s in (dest / "usage.jsonl").read_text().splitlines()
        ]

    def call(self, req, left, check):
        i = len(self.drift)
        if i >= self.limit:
            raise ValueError("unexpected dispatch")
        raw = read(self.dest / f"cli-{i}.json")
        state = req["repair_state"]
        messages = [
            e["item"]["text"]
            for e in raw["events"]
            if e["type"] == "item.completed" and e["item"]["type"] == "agent_message"
        ]
        answer = cli_host.decode_action(messages[-1], state_aware=True)
        if (
            raw["answer"] != cli_host.decode_action(messages[-1])
            or raw.get("malformed_action")
            or raw["requested_state"] != state
            or raw["repair_state"] != state
            or raw["empty_operations"] != (json.loads(answer)["tool_calls"] == [])
            or any(
                t["name"] not in cli_host.catalog(req["prompt"])
                for t in json.loads(answer)["tool_calls"]
            )
        ):
            raise ValueError("action or workspace drift")
        self.drift.append(fingerprint(req) != self.records[i]["request_digest"])
        return dict(raw, answer=answer)


def population():
    _, audit = slate.inputs(PROTOCOL, INVENTORY)
    plan = read(PANEL / "paired.json")
    rows = paired_run.audited(plan, PANEL)
    if rows != read(PANEL / "paired-ledger.json"):
        raise ValueError("archived evidence mismatch")
    amounts = {
        r["key"]: charges(PANEL / "trials" / r["key"], r)
        for r in rows
        if r["status"] != "unrun"
    }
    maximum = max(
        max(amounts[r["key"]])
        for r in rows
        if r["arm"] == "old" and r["key"] in amounts
    )
    selected = {r["key"]: r for r in rows if r["arm"] == "new" and r["key"] in amounts}
    if len(selected) != 144 or len(amounts) != 288 or maximum != 87330:
        raise ValueError("changed population")
    release = read(PROOF)["release"]
    binary = production.production_binary(release, Path.home() / "promotions")
    design = dict(
        version=transport.version(),
        release=release,
        panel=fingerprint(plan),
        ledger=fingerprint(rows),
        usage=fingerprint(amounts),
        cap=audit["new_cap"],
        sources={
            f: digest(Path(f))
            for f in ("checkpoint.py", "slate.py", "guide/checkpoint.md")
        },
        policies=dict(earlier=maximum, half=slate.CAP // 2),
    )
    plan.update(
        binary=dict(binary=str(binary), sha256=release["binary"]),
        scope="offline checkpoint replay",
        token_cap=slate.CAP,
        transport="codex-cli",
        paired_protocol=False,
    )
    return design, plan, selected, amounts


def replay(plan, task, row, count, reserve, dest):
    src = PANEL / "trials" / row["key"]
    dest.mkdir(parents=True)
    broker = Script(src, count)
    guard = Checkpoint(reserve, dest) if reserve else None
    result = cli_study.trial(plan, task, "A", dest, 240, broker, checkpoint=guard)
    write(dest / "replay.json", result)
    if (
        result["status"] not in report.GRADES
        or result["calls"] != count
        or result["tokens"] != sum(charges(src, row)[:count])
        or (guard and not guard.active)
    ):
        raise ValueError((dest, result))
    submission = files(dest / "submission")
    if guard and guard.snapshot != submission:
        raise ValueError("submission changed after stop")
    return dict(
        calls=count,
        tokens=result["tokens"],
        status=result["status"],
        handoff=result["handoff"],
        edits=result["edits"],
        drift=sum(broker.drift),
        same_files=submission == files(src / "submission"),
        evidence=fingerprint(files(dest)),
    )


def execute(out, lock):
    design, plan, rows, amounts = population()
    if fingerprint(design) != lock or read(out / "design.json") != design:
        raise ValueError("changed protocol")
    tasks = {t["id"]: t for t in plan["tasks"]}

    def run(key):
        row = rows[key]
        task = tasks[row["task"]]
        counts = {p: boundary(amounts[key], r) for p, r in design["policies"].items()}
        if min(counts.values()) == row["calls"] and key not in (
            "frame_clock.2.new",
            "frame_clock.1.new",
        ):
            return key, {}
        observed = {}
        for p, n in {"full": row["calls"], **counts}.items():
            if p != "full" and n == row["calls"]:
                continue
            observed[p] = replay(
                plan, task, row, n, design["policies"].get(p), out / key / p
            )
            print(key, p, observed[p]["status"], observed[p]["handoff"], flush=True)
        return key, observed

    with ThreadPoolExecutor(max_workers=3) as pool:
        results = dict(pool.map(run, sorted(rows)))
    write(out / "replays.json", results)
    print(fingerprint(results))


if __name__ == "__main__":
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("out", type=Path)
    args.add_argument("--lock")
    opt = args.parse_args()
    if opt.lock:
        execute(opt.out, opt.lock)
    else:
        design = population()[0]
        write(opt.out / "design.json", design)
        print(fingerprint(design))
