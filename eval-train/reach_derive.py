#!/usr/bin/env python3
"""Rebuild stored local runs as a reach bank without model calls.

    reach_derive.py derive PLAN OUT --runs FOLDER[,FOLDER] --binary RIG --profile TOML [--jobs 4]
    reach_derive.py sizes OUT [--endpoint URL]

The runs of the December 18 local loop (local-gen.wpXjiGUE) kept each reply's text and tool calls in
trace.jsonl and its token counts and output limit in usage.jsonl, but not the requests or the model's
reasoning. `derive` feeds those replies, in order, to the given build (callrecord.CallMeter in_order) with
the stored run's clock: the kernel grants RATE output tokens per second left, so each call's output limit
gives the seconds it had left. The new run's requests, today's digests and the stored replies become an
ordinary bank. A run counts as rebuilt only when it made as many requests as the stored run and its edited
files and grade equal the stored ones; the others are marked `not_rebuilt` and kept out of the bank.

The rebuilt requests omit the reasoning the stored run resent with each earlier reply, so a continuation from
a rebuilt state is not the stored run's continuation: compare a candidate's continuation with the unchanged
parent's continuation from the same state, not with the stored outcome alone.

`sizes` sets each rebuilt request's token count (the proxy counts every request) against the stored prompt
size, which tells how much of each stored request was the resent reasoning.
"""

import argparse
import json
import os
import re
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import threading
import time

import callrecord as cr
import reach_kernel
from eval_suite import campaign

# trace.jsonl names a kernel tool in the hand-written loop's words (kernel_run.rs, traced_name).
PROVIDER = {"read_file": "read", "list_dir": "list", "search_files": "search", "edit_file": "edit",
            "write_file": "write", "run_shell": "shell"}
ARMS = (".parent", ".h0")


def lefts(use):
    """Seconds left at each call: exact where the output limit was set by the clock, else carried from the
    nearest exact reading by the calls' start times."""
    start = [u["timestamp"] - u["latency_ms"] / 1000 for u in use]
    exact = {k: u["requested_output_tokens"] // cr.RATE for k, u in enumerate(use)
             if u.get("requested_output_tokens") and u["requested_output_tokens"] % cr.RATE == 0}
    out = []
    for k in range(len(use)):
        if k in exact:
            out.append(exact[k])
            continue
        if not exact:
            out.append(None)
            continue
        j = min(exact, key=lambda i: abs(i - k))
        out.append(max(0, round(exact[j] - (start[k] - start[j]))))
    return out


# rig-core tool/feedback.rs output_limit_feedback: the call's raw arguments were cut at the output limit, and
# the trace keeps them as the harness repaired them. The echo gives their first ECHOED_CHARS and the rest's length.
CUT = re.compile(r"Not run: your reply reached the output limit before `[^`]+`'s arguments ended\..*?"
                 r"The arguments began: (?P<began>.*?)(?:\u2026 \((?P<more>\d+) more characters\))?$", re.S)


def cut_arguments(repaired, began):
    """The raw arguments of a call cut at the output limit: the repaired object's text, cut to the stored length.
    They must not parse, or the harness would run the call."""
    head = began["began"]
    length = len(head) + int(began["more"] or 0)
    raw = repaired[:length] if repaired.startswith(head) else head
    while raw:
        try:
            json.loads(raw)
        except ValueError:
            break
        raw = raw[:-1]
    return raw


def stored_calls(folder):
    """Call records rebuilt from one stored attempt's trace and usage ledger."""
    steps = [s for s in map(json.loads, (folder / "trace.jsonl").read_text().splitlines()) if s.get("source") == "agent"]
    use = [json.loads(x) for x in (folder / "usage.jsonl").read_text().splitlines() if x.strip()]
    if len(steps) != len(use):
        raise ValueError(f"{len(steps)} trace steps against {len(use)} calls")
    calls = []
    for k, (step, u, left) in enumerate(zip(steps, use, lefts(use))):
        tools, cut_calls = [], 0
        seen = {o.get("call_id"): str(o.get("content")) for o in step.get("observations") or []}
        for c in step.get("tool_calls") or []:
            a = c.get("arguments")
            raw = a if isinstance(a, str) else json.dumps(a, separators=(",", ":"), ensure_ascii=False)
            began = CUT.match(seen.get(c["id"], ""))
            if began:
                raw = cut_arguments(raw, began)
                cut_calls += 1
            tools.append(dict(id=c["id"], name=PROVIDER.get(c["name"], c["name"]), arguments=raw))
        prompt, output = u["provider_prompt_tokens"], u["provider_completion_tokens"]
        cut = cut_calls or (u.get("requested_output_tokens") and output >= u["requested_output_tokens"])
        limits = {k_: u[k_] for k_ in ("reasoning_budget_tokens",) if u.get(k_) is not None}
        if u.get("requested_output_tokens"):
            limits["max_tokens"] = u["requested_output_tokens"]
        calls.append(dict(route="kernel", k=k, request_digest=None, limits=limits, seed=None, reply=None,
                          synth=dict(content=step.get("message") or "", tool_calls=tools, prompt_tokens=prompt,
                                     completion_tokens=output),
                          finish="length" if cut else ("tool_calls" if tools else "stop"),
                          usage=dict(fresh_input=prompt, cached_input=0, output=output, reasoning=None,
                                     seconds=round(u["latency_ms"] / 1000, 3)),
                          left=left, free=False, replayed=False))
    return calls


def sources(roots):
    for root in roots:
        for block in sorted(p for p in Path(root).iterdir() if p.is_dir()):
            for folder in sorted(block.iterdir()):
                if folder.is_dir() and folder.name.endswith(ARMS) and (folder / "result.json").is_file():
                    yield block.name, folder


def derive_one(plan, tasks, build, out, block, folder):
    result = campaign.read(folder / "result.json")
    tid = result["task"]
    key = f"{tid}.{block}.{folder.name.rsplit('.', 1)[1]}"
    evidence = out / "trials" / key
    evidence.mkdir(parents=True)
    entry = dict(key=key, task=tid, arm="A", stored_status=result["status"], passed=result["status"] == "pass",
                 source=str(folder), block=block, stored_calls=result.get("calls"), tokens=result.get("tokens"),
                 output=result.get("output"), seconds=result.get("seconds"), handoff=result.get("handoff"))
    started = time.monotonic()
    try:
        calls = stored_calls(folder)
        meter, status, edits, handoff, files, data = reach_kernel.attempt(
            plan, tasks[tid], build, evidence, calls, live=False, keep_requests=True, in_order=True)
        made = cr.load(evidence)
        kept = folder / "submission"
        same_files = all(
            files[n] == ((kept / n) if (kept / n).is_file() else (Path(tasks[tid]["folder"]) / "workspace" / n)).read_text()
            for n in tasks[tid]["editable"] if files[n] is not None) and all(files[n] is not None for n in tasks[tid]["editable"])
        same_limits = sum(1 for r, c in zip(made, calls) if (r.get("limits") or {}).get("max_tokens") == c["limits"].get("max_tokens"))
        entry.update(calls=len(made), rebuilt_status=status, rebuilt_handoff=handoff, same_files=same_files,
                     fewer=len(made) < len(calls), extra=meter.at is not None, same_limits=same_limits,
                     worker=data.get("status"), replay_seconds=round(time.monotonic() - started, 1))
        ok = (len(made) == len(calls) and meter.at is None and same_files and status == result["status"])
        entry["status"] = result["status"] if ok else "not_rebuilt"
        # The bank's records: today's requests and limits with the stored replies, as if recorded.
        for r in made:
            r.update(replayed=False, derived=True)
            campaign.write(evidence / f"call-{r['k']}.json", r)
    except Exception as exc:  # noqa: BLE001
        entry.update(status="not_rebuilt", error=f"{type(exc).__name__}: {str(exc)[:200]}", calls=0)
    return entry


def derive(args):
    source = campaign.read(args.plan)
    out = args.out.resolve()
    (out / "trials").mkdir(parents=True)
    build = campaign._arm(Path.cwd(), dict(binary=args.binary, profile=args.profile))
    tasks = {t["id"]: t for t in source["tasks"]}
    plan = dict(source, route="kernel", solver=dict(reach_kernel.SOLVER, seconds=240), binary=build,
                tasks=list(tasks.values()), recorded=time.strftime("%Y-%m-%d %H:%M:%S"), delivery_metrics=True,
                verified_local=True, derived_from=args.runs)
    campaign.write(out / "plan.json", plan)
    work = [(b, f) for b, f in sources(args.runs.split(",")) if campaign.read(f / "result.json")["task"] in tasks]
    ledger, lock = [], threading.Lock()

    def run(item):
        if (out / "STOP").exists():
            return
        e = derive_one(plan, tasks, build, out, *item)
        with lock:
            ledger.append(e)
            ledger.sort(key=lambda x: x["key"])
            campaign.write(out / "ledger.json", ledger)
            print(f"{len(ledger)}/{len(work)} {e['key']} stored {e['stored_status']} -> {e['status']} "
                  f"rebuilt {e.get('rebuilt_status')} files {e.get('same_files')} calls {e.get('calls')}/{e.get('stored_calls')} "
                  f"limits {e.get('same_limits')} {e.get('error') or ''}", flush=True)

    with ThreadPoolExecutor(args.jobs) as pool:
        list(pool.map(run, work))
    good = [e for e in ledger if e["status"] != "not_rebuilt"]
    print(f"rebuilt {len(good)} of {len(ledger)}", flush=True)


def sizes(args):
    """Tokens of each rebuilt request (the proxy's count, kept in the call record) against the stored prompt."""
    out = args.out.resolve()
    rows = []
    for e in campaign.read(out / "ledger.json"):
        if e["status"] == "not_rebuilt":
            continue
        use = [json.loads(x) for x in (Path(e["source"]) / "usage.jsonl").read_text().splitlines() if x.strip()]
        for r in cr.load(out / "trials" / e["key"]):
            if r.get("counted") is None:
                continue
            k = r["k"]
            rows.append(dict(key=e["key"], k=k, rebuilt=r["counted"], stored=use[k]["provider_prompt_tokens"],
                             earlier_output=sum(x["provider_completion_tokens"] for x in use[:k])))
    first = [r for r in rows if r["k"] == 0]
    later = [r for r in rows if r["k"] > 0]
    summary = dict(requests=len(rows), first=len(first), first_same=sum(r["rebuilt"] == r["stored"] for r in first),
                   later=len(later), later_rebuilt=sum(r["rebuilt"] for r in later),
                   later_stored=sum(r["stored"] for r in later),
                   later_larger_than_stored=sum(r["rebuilt"] > r["stored"] for r in later),
                   gap_share_of_earlier_output=round(sum(r["stored"] - r["rebuilt"] for r in later)
                                                     / max(1, sum(r["earlier_output"] for r in later)), 4))
    campaign.write(out / "sizes.json", dict(summary=summary, rows=rows))
    print(json.dumps(summary, indent=1))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="action", required=True)
    p = sub.add_parser("derive")
    p.add_argument("plan", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--runs", required=True, help="comma-separated folders of blocks of stored attempts")
    p.add_argument("--binary", required=True)
    p.add_argument("--profile", required=True)
    p.add_argument("--jobs", type=int, default=4)
    p = sub.add_parser("sizes")
    p.add_argument("out", type=Path)
    args = ap.parse_args()
    if args.action == "sizes":
        return sizes(args)
    if os.environ.get("CODEBOX_EVAL_DESKTOP") != "1":
        ap.error("requires the isolated desktop evaluator (CODEBOX_EVAL_DESKTOP=1)")
    derive(args)


if __name__ == "__main__":
    main()
