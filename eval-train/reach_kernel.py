"""The kernel route for reach: the harness calls an OpenAI-compatible endpoint itself (the local coder, or any
provider the token proxy can meter), and every call passes through callrecord.CallMeter.

record   Run a build on a task list and keep every call: the bank a later candidate is replayed against.
         Attempts made before the evaluation clock existed have no call records: their requests were not
         kept, and each later request resends the model's reasoning, which their traces omit. reach_derive.py
         rebuilds them by feeding their replies in order to the current build and keeps those whose files
         and grade come out the same.

reach.py uses `stored` and `one` from here when an inventory's plan says route "kernel".
"""

import argparse
import contextlib
import fcntl
import json
import os
import random
import shutil
import tempfile
import time
from pathlib import Path

import callrecord as cr
from eval_suite import campaign, workers
from luna import controller

SOLVER = dict(endpoint="http://127.0.0.1:8080/v1", model="coder", window=16384, reserve=4096,
              effort="xhigh", seconds=240, shell=60)
USABLE = ("pass", "fail", "missing_edit")


def question(task):
    return ("Fix the C++ implementation in " + ", ".join(task["editable"]) + ". " + task["prompt"]
            + "\nSave the changes on disk. Only change the listed files. Stay inside this task. "
            "Run sh check.sh and report the result.")


def config_of(plan):
    s = dict(SOLVER, **(plan.get("solver") or {}))
    config = dict(plan, objective="local_accuracy", model=s["model"], endpoint=s["endpoint"], token_cap=None,
                  timeout=s["seconds"], shell_timeout=s["shell"], context_window=s["window"],
                  reply_reserve=s["reserve"], reasoning_effort=s["effort"], retries=0)
    if plan.get("verified_local", True):
        config["panel_test_seconds"] = config["shell_timeout"]
    return config, s


def usage_line(record):
    """A call record in the shape reach.py's bank and screen read for every route."""
    u = record["usage"]
    return dict(provider_prompt_tokens=u["fresh_input"] + u["cached_input"], provider_completion_tokens=u["output"],
                cached_input=u["cached_input"], seconds=u.get("seconds") or 0, request_digest=record.get("request_digest"),
                record=record)


def stored(inventory):
    """Complete kernel attempts with one call record per call, as reach.stored returns them."""
    plan = campaign.read(inventory / "plan.json")
    tasks = {t["id"]: t for t in plan["tasks"]}
    rows = []
    for entry in campaign.read(inventory / "ledger.json"):
        if entry["status"] not in USABLE:
            continue
        folder = inventory / "trials" / entry["key"]
        calls = cr.load(folder)
        if not calls or len(calls) != entry["calls"] or any(c.get("reply") is None for c in calls):
            continue
        rows.append((entry, folder, [usage_line(c) for c in calls]))
    return plan, tasks, rows


def attempt(plan, task, build, evidence, calls=(), live=True, force_at=None, seed=None, free_close=False, purse=None,
            keep_requests=False, in_order=False):
    """One attempt of `build` on `task`. With stored `calls` it replays them first. Returns (meter, status,
    edits, handoff, tree-equal-to-stored function inputs)."""
    config, s = config_of(plan)
    home = Path(task["folder"])
    if campaign.fingerprint(workers.files(home)) != task["sha256"]:
        raise ValueError("task changed")
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        tree = work / "project"
        shutil.copytree(home / "workspace", tree)
        before = workers.files(tree)
        meter = cr.CallMeter(s["endpoint"], expected_model=s["model"], context_window=s["window"],
                             reply_reserve=s["reserve"], timeout_secs=s["seconds"],
                             log_path=evidence / "usage.jsonl", reasoning_effort=s["effort"])
        meter.tree, meter.names, meter.variant, meter.dest = tree, before, "parent", evidence
        meter.started = time.monotonic()
        meter.setup(evidence, stored=calls, live=live, force_at=force_at, seed=seed, free_close=free_close, purse=purse,
                    keep_requests=keep_requests, in_order=in_order)
        data = workers.solve(config, build, work, [question(task)], evidence, controller_meter=meter)
        handoff = controller.completion(evidence / "output.jsonl")
        status, edits = data["status"], []
        if data["status"] == "ok" and handoff != "unparseable":
            status, edits = controller.grade(config, task, tree, before, evidence)
        files = {n: (tree / n).read_text() if (tree / n).is_file() else None for n in task["editable"]}
        return meter, status, edits, handoff, files, data


def one(plan, task, entry, folder, use, build, out, live=None, force_at=None, purse=None, repeat=0, seed=None):
    """reach.one for the kernel route: replay the stored attempt, and with `live` continue it on the model."""
    key = entry["key"]
    evidence = out / "trials" / (key if not repeat else f"{key}.r{repeat + 1}")
    evidence.mkdir(parents=True)
    calls = [u["record"] for u in use]
    row = dict(key=key, task=entry["task"], stored_status=entry["status"], stored_calls=len(calls),
               matched=0, at=None, why=None, status=None, tokens=0, calls=0, handoff=None, error=None,
               free=[], freed_tokens=0, replayed_tokens=0, same_files=None, repeat=repeat)
    try:
        meter, status, edits, handoff, files, data = attempt(
            plan, task, build, evidence, calls, live=bool(live), force_at=force_at,
            seed=None if seed is None else f"{seed}:{key}:{repeat}", free_close=bool(build.get("free_close")), purse=purse,
            keep_requests=bool(build.get("keep_requests")))
        made = cr.load(evidence)
        row.update(matched=meter.matched, at=meter.at, why=meter.why, handoff=handoff, free=meter.free,
                   calls=sum(1 for r in made if not r.get("replayed")))
        row["tokens"] = sum(cr.spent(r) for r in made)
        row["replayed_tokens"] = sum(cr.whole(calls[r["k"]]) for r in made if r.get("replayed"))
        row["freed_tokens"] = sum(cr.whole(calls[r["k"]]) for r in made if r.get("free") and r["k"] < len(calls))
        if row["at"] is None and len(made) != len(calls):
            row["at"], row["why"] = len(made), "fewer requests"
        if meter.blocked == "replay differs":
            row["unresolved"] = True
            row["status"] = None
            return row
        if meter.blocked == "budget":
            row["handoff"] = "budget_exhausted"
        kept = folder / "submission"
        row["same_files"] = all(
            files[n] == ((kept / n) if (kept / n).is_file() else (Path(task["folder"]) / "workspace" / n)).read_text()
            for n in task["editable"] if files[n] is not None) and all(files[n] is not None for n in task["editable"])
        if data["status"] != "ok" and status == data["status"]:
            row["error"] = f"worker {data['status']}"
        row["status"] = status if status in USABLE or status == "violation" else None
        if row["status"] is None and not row["error"]:
            row["error"] = f"no grade: {status}"
        row["edits"] = edits
    except Exception as exc:  # noqa: BLE001
        row["error"] = (str(exc)[:180]) or type(exc).__name__
    if live or build.get("record"):
        cr.observe(plan, evidence, row)
    return row


def record(args):
    """A bank: every task of the plan run `repeats` times by the build, every call kept."""
    source = campaign.read(args.plan)
    out = args.out.resolve()
    (out / "trials").mkdir(parents=True)
    arm = campaign._arm(Path.cwd(), dict(binary=args.binary, profile=args.profile) if args.profile else dict(binary=args.binary))
    tasks = [t for t in source["tasks"] if not args.tasks or t["id"] in args.tasks.split(",")]
    plan = dict(source, route="kernel", solver=dict(SOLVER, seconds=args.seconds), binary=arm,
                tasks=tasks, recorded=time.strftime("%Y-%m-%d %H:%M:%S"), delivery_metrics=True, verified_local=True)
    campaign.write(out / "plan.json", plan)
    order = [(t["id"], r) for r in range(args.repeats) for t in tasks]
    random.Random(args.seed).shuffle(order)
    ledger = []
    by = {t["id"]: t for t in tasks}
    for n, (tid, r) in enumerate(order, 1):
        if (out / "STOP").exists():
            break
        key = f"{tid}.r{r + 1}"
        evidence = out / "trials" / key
        evidence.mkdir()
        started = time.monotonic()
        try:
            _, status, _, handoff, _, _ = attempt(plan, by[tid], arm, evidence, keep_requests=args.keep_requests)
            error = None if status in USABLE or status == "violation" else str(status)
        except Exception as exc:  # noqa: BLE001
            status, handoff, error = "invalid", None, str(exc)[:180]
        made = cr.load(evidence)
        entry = dict(key=key, task=tid, arm="A", status=status, passed=status == "pass", calls=len(made),
                     tokens=sum(cr.whole(r) for r in made), output=sum(r["usage"]["output"] for r in made),
                     seconds=round(time.monotonic() - started, 1), handoff=handoff, error=error)
        cr.observe(plan, evidence, entry)
        ledger.append(entry)
        campaign.write(out / "ledger.json", ledger)
        print(f"{n}/{len(order)} {key} {status} calls {entry['calls']} tokens {entry['tokens']} "
              f"output {entry['output']} {entry['seconds']}s", flush=True)
    print(f"{sum(e['passed'] for e in ledger)} of {len(ledger)} passed", flush=True)


def subset(bank, out, tasks):
    """A bank holding only some tasks' attempts: plan and ledger filtered, attempt folders linked, not copied."""
    bank, out = Path(bank).resolve(), Path(out).resolve()
    plan = campaign.read(bank / "plan.json")
    keep = set(tasks)
    (out / "trials").mkdir(parents=True)
    ledger = [e for e in campaign.read(bank / "ledger.json") if e["task"] in keep]
    for e in ledger:
        (out / "trials" / e["key"]).symlink_to(bank / "trials" / e["key"])
    campaign.write(out / "plan.json", dict(plan, tasks=[t for t in plan["tasks"] if t["id"] in keep], subset_of=str(bank)))
    campaign.write(out / "ledger.json", ledger)
    return len(ledger)


def closing(args):
    """What share of a bank's tokens went to calls that only asked for the closing report (Phase 7), read at
    zero tokens from the requests the bank kept (record --keep-requests)."""
    _, _, rows = stored(args.bank.resolve())
    total = dict(calls=0, output=0, input=0, seconds=0.0)
    closing_ = dict(calls=0, output=0, input=0, seconds=0.0, runs=0, passed_runs=0)
    missing = 0
    for entry, folder, use in rows:
        hit = False
        for k, u in enumerate(use):
            r = u["record"]["usage"]
            total["calls"] += 1
            total["output"] += r["output"]
            total["input"] += r["fresh_input"] + r["cached_input"]
            total["seconds"] += r.get("seconds") or 0
            req = folder / f"request-{k}.json"
            if not req.is_file():
                missing += 1
                continue
            if cr.closing_only(campaign.read(req)["body"].get("messages") or []):
                hit = True
                closing_["calls"] += 1
                closing_["output"] += r["output"]
                closing_["input"] += r["fresh_input"] + r["cached_input"]
                closing_["seconds"] += r.get("seconds") or 0
        closing_["runs"] += hit
        closing_["passed_runs"] += hit and entry["status"] == "pass"
    out = dict(runs=len(rows), total=total, closing=closing_, requests_missing=missing,
               output_share=round(closing_["output"] / total["output"], 4) if total["output"] else None,
               seconds_share=round(closing_["seconds"] / total["seconds"], 4) if total["seconds"] else None)
    print(json.dumps(out, indent=1))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="action", required=True)
    p = sub.add_parser("record")
    p.add_argument("plan", type=Path, help="a plan.json holding tasks and image")
    p.add_argument("out", type=Path)
    p.add_argument("--binary", required=True)
    p.add_argument("--profile")
    p.add_argument("--tasks", help="comma-separated task ids; default all")
    p.add_argument("--repeats", type=int, default=1)
    p.add_argument("--seconds", type=int, default=240)
    p.add_argument("--seed", type=int, default=20261219)
    p.add_argument("--keep-requests", action="store_true", help="save each request the model was sent")
    p = sub.add_parser("subset", help="a bank of some tasks only, sharing the attempt folders")
    p.add_argument("bank", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--tasks", required=True)
    p = sub.add_parser("closing", help="share of tokens spent on closing-report calls")
    p.add_argument("bank", type=Path)
    args = ap.parse_args()
    if args.action == "closing":
        return closing(args)
    if args.action == "subset":
        return print(subset(args.bank, args.out, args.tasks.split(",")), "attempts")
    if os.environ.get("CODEBOX_EVAL_DESKTOP") != "1":
        ap.error("requires the isolated desktop evaluator (CODEBOX_EVAL_DESKTOP=1)")
    with desktop():
        record(args)


@contextlib.contextmanager
def desktop():
    """One evaluation on the local model at a time: the lock local_gen.py and the desktop runners hold."""
    with (Path.home() / "runs/desktop.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        yield


if __name__ == "__main__":
    main()
