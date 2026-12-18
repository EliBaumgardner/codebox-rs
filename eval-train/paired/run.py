"""Frozen matched CLI comparisons with prospective stopping and offline audit."""

import argparse
import shlex
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
import fcntl
from pathlib import Path
from random import Random
import time
import threading

from eval_suite import campaign, workers
from luna import cli_study, protocol, controller, report
from .rule import STANDARD, PRECISE, assess, validate


def schedule(tasks, looks, seed):
    validate(looks)
    first = Random(seed)
    names = sorted(t["id"] for t in tasks)
    reversed_order = {t: bool(first.getrandbits(1)) for t in names}
    queue = []
    for block in range(looks[-1][0]):
        first.shuffle(names)
        for name in names:
            order = ("new", "old") if reversed_order[name] ^ (block % 2) else ("old", "new")
            for arm in order:
                queue.append(dict(task=name, block=block, arm=arm, key=f"{name}.{block}.{arm}"))
    return queue


def identity():
    return {p.name: workers.digest(p) for p in Path(__file__).parent.glob("*.py")}


def audited(plan, root):
    rows = report.ledger(plan, root)
    for r in rows:
        if r["status"] not in report.GRADES:
            continue
        dest = root / "trials" / r["key"]
        calls = [campaign.read(dest / f"cli-{i}.json") for i in range(r["calls"])]
        new = r["arm"] == "new"
        if any(
            ("repair_state" in c) != new or c.get("repair_state") != c.get("requested_state")
            for c in calls
        ):
            raise ValueError("unmatched intervention state")
        if not calls or (new and calls[0]["repair_state"]["phase"] != "initial"):
            raise ValueError("missing initial state")
        r["clarifications"] = sum(c.get("repair_state", {}).get("correction", False) for c in calls)
        r["unstable"] = (dest / "disagreement.json").exists()
        r["first_empty"] = calls[0].get("empty_operations")
        if r["clarifications"] > 1:
            raise ValueError("duplicate correction")
    return rows


def metrics(rows):
    parts = {}
    for arm in ("old", "new"):
        group = [r for r in rows if r["arm"] == arm]
        if not group:
            continue
        by_task = {}
        for row in group:
            by_task.setdefault(row["task"], []).append(row)
        distinct = {len(v) for v in by_task.values()}
        part = report.counts(group)
        part.update(
            calls=sum(r.get("calls", 0) for r in group),
            unstable=sum(r.get("unstable", False) for r in group),
            clarification_count=sum(r.get("clarifications", 0) for r in group),
            recovered=sum(bool(r.get("clarifications")) and r.get("passed", False) for r in group),
        )
        if (
            len(distinct) == 1
            and min(distinct) > 1
            and all(r["status"] in report.GRADES for r in group)
        ):
            k = len(group) // len(by_task)
            outcomes = [[int(r["passed"]) for r in v] for v in by_task.values()]
            part.update(
                disagreement=sum(report.discordance(x) for x in outcomes) / len(outcomes),
                repeat_histogram=dict(Counter(str(sum(x)) for x in outcomes)),
                single_panel_sd=(sum(report.discordance(x) for x in outcomes) / 2) ** 0.5
                / len(outcomes),
                k=k,
            )
        parts[arm] = part
    return parts


def analyze(plan, root, end):
    rows = audited(plan, root)
    for i, row in enumerate(rows):
        if i >= end and row["status"] != "unrun":
            raise ValueError("observation beyond decision look")
    completed = rows[:end]
    decision = assess(
        plan["tasks"], completed, plan["looks"], proposals=plan["proposals"], seed=plan["seed"]
    )
    return dict(
        plan=campaign.fingerprint(plan),
        decision=decision,
        metrics=metrics(completed),
        slots=end,
        records=campaign.fingerprint(completed),
    )


def prepare(root, broker, profile, seed, proposals):
    base = campaign.read(root / "plan.json")
    protocol.check_frozen(base)
    from luna.__main__ import verified_controls

    verified_controls(root, base)
    looks = STANDARD if profile == "standard" else PRECISE
    if not 1 <= proposals <= 100:
        raise ValueError("invalid number of planned candidates")
    plan = dict(
        base,
        cli=broker.info,
        revision=cli_study.MODEL,
        transport="codex-cli",
        token_cap=None,
        paired_protocol=identity(),
        delivery="state-aware",
        looks=[list(x) for x in looks],
        proposals=proposals,
        seed=seed,
        schedule=schedule(base["tasks"], looks, seed),
        grade_limit=30,
    )
    campaign.lock(root / "paired.json", plan)
    return plan


def job(t):
    # The fixed hidden and public commands run in clean isolated graders.
    return dict(t, test_command="timeout -k 3s 30s sh -ec " + shlex.quote(t["test_command"]))


def probe(plan, root, broker):
    def execute(cfg, task, arm, dest, timeout):
        return cli_study.trial(
            cfg, job(task), "new" if arm == "A" else "old", dest, timeout, broker
        )

    controller.delivery(plan, root / "delivery", execute=execute)
    campaign.write(
        root / "delivery.json",
        dict(
            plan=campaign.fingerprint(plan),
            receipt=campaign.fingerprint(workers.files(root / "delivery")),
        ),
    )


def run(plan, root, broker):
    if campaign.read(root / "delivery.json") != dict(
        plan=campaign.fingerprint(plan),
        receipt=campaign.fingerprint(workers.files(root / "delivery")),
    ):
        raise ValueError("unqualified route")
    directory = root / "trials"
    directory.mkdir()
    start = time.monotonic()
    tasks = {t["id"]: job(t) for t in plan["tasks"]}
    step = 2 * len(tasks)
    stop = threading.Event()
    reasons = []

    def halt(reason):
        stop.set()
        if reason not in reasons:
            reasons.append(reason)

    def pair(slots):
        for s in slots:
            if stop.is_set():
                return
            if time.monotonic() - start + plan["timeout"] >= plan["wall_seconds"]:
                halt("insufficient time for a full assignment")
                return
            d = directory / s["key"]
            d.mkdir()
            campaign.write(d / "reservation.json", s)
            row = cli_study.trial(plan, tasks[s["task"]], s["arm"], d, plan["timeout"], broker)
            campaign.write(d / "result.json", dict(**s, **row))
            campaign.write(d / "receipt.json", report.evidence_hash(d))
            if row["status"] not in report.GRADES or row["tokens"] is None:
                halt("unverified grade, timeout or missing usage")

    with ThreadPoolExecutor(plan["jobs"]) as pool:
        done = 0
        for k, alpha in plan["looks"]:
            end = k * step
            list(pool.map(pair, [plan["schedule"][i : i + 2] for i in range(done, end, 2)]))
            if stop.is_set():
                break
            done = end
            result = analyze(plan, root, end)
            campaign.lock(root / f"look-{k}.json", result)
            cli_study.send(dict(progress=result))
            if result["decision"]["action"] != "continue":
                break
    elapsed = time.monotonic() - start
    if elapsed > plan["wall_seconds"]:
        halt("overrun")
    campaign.write(
        root / "execution.json", dict(reasons=reasons, seconds=elapsed, completed_slots=done)
    )
    audit(plan, root)


def audit(plan, root):
    protocol.check_frozen(campaign.read(root / "plan.json"))
    if identity() != plan["paired_protocol"]:
        raise ValueError("analysis code changed")
    rows = audited(plan, root)
    execution = campaign.read(root / "execution.json")
    done = execution["completed_slots"]
    for k, _ in plan["looks"]:
        end = k * 2 * len(plan["tasks"])
        if end > done:
            break
        expected = campaign.read(root / f"look-{k}.json")
        history = rows[:end]
        actual = dict(
            plan=campaign.fingerprint(plan),
            decision=assess(
                plan["tasks"],
                history,
                plan["looks"],
                seed=plan["seed"],
                proposals=plan["proposals"],
            ),
            metrics=metrics(history),
            slots=end,
            records=campaign.fingerprint(history),
        )
        if actual != expected:
            raise ValueError("decision does not replay")
    campaign.lock(root / "paired-ledger.json", rows)
    cli_study.send(dict(progress=execution))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("action", choices=("probe", "run", "audit"))
    p.add_argument("root", type=Path)
    p.add_argument("--seed", type=int, default=20261229)
    p.add_argument("--profile", choices=("standard", "precision"), default="standard")
    p.add_argument("--proposals", type=int, default=1)
    args = p.parse_args()
    root = args.root.resolve()
    with (root / "controller.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if args.action == "audit":
            audit(campaign.read(root / "paired.json"), root)
        else:
            broker = cli_study.Broker()
            plan = prepare(root, broker, args.profile, args.seed, args.proposals)
            (probe if args.action == "probe" else run)(plan, root, broker)


if __name__ == "__main__":
    main()
