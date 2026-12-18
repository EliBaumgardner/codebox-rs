"""Finite diagnostic for the local coder. Uses the qualified panel and isolated grader."""

import argparse
import fcntl
import json
import os
import random
import shutil
import time
import tomllib
from pathlib import Path
from efficiency import audit, prepare, run, transport
from eval_suite import campaign as c, workers
from luna import protocol
from luna.__main__ import verified_controls

TASKS = (
    "build_slice",
    "console_calls",
    "analysis_handoff",
    "rate_bridge",
    "host_status",
    "orphan_voice",
)
ARMS = ("control", "copy", "small", "reserve")
SEED = 20261216


def slots(names=TASKS, arms=ARMS):
    rng = random.Random(SEED)
    result = []
    for block in (1, 2):
        pairs = [(t, a) for t in names for a in arms]
        rng.shuffle(pairs)
        for t, a in pairs:
            result.append(dict(task=t, arm=a, block=block, key=f"{block}.{t}.{a}"))
    return result


def delivery_probe(folder):
    """Exercise the real read trigger in both unscored checks, never the scored tasks."""
    task = prepare.probe(folder)
    task["prompt"] = (
        "First call the read tool on answer.hpp and wait for its result before editing. "
        + task["prompt"]
    )
    return task


def configure_focused(paths, reference_binary):
    """Pair the frozen correction worker with the revised one on the same profile."""
    if reference_binary is None:
        raise ValueError("focused mode needs a reference binary")
    paths["plain"] = paths["control"]
    paths["checked"] = paths["reserve"]
    paths["control"] = c._arm(Path.cwd(), dict(binary=str(reference_binary.resolve()), profile=paths["reserve"]["profile"]))
    if paths["control"]["sha256"] == paths["checked"]["sha256"]:
        raise ValueError("the focused policy needs a distinct build")
    return slots(TASKS, ("control", "checked"))


def inputs(source, baseline, binary, out, mode, reference_binary=None):
    old = c.read(source / "plan.json")
    verified_controls(source, old)
    reference = c.read(baseline / "manifest.json")
    if reference["panel"] != old["panel_hash"] or reference["image"] != old["image"]:
        raise ValueError("different panel or image")
    plan = protocol.freeze(Path(old["root"]), binary, old["image"], old["seed"], 1)
    protocol.check_frozen(plan)
    if plan["tasks"] != old["tasks"] or plan["panel_hash"] != old["panel_hash"]:
        raise ValueError("changed task inputs")
    server = transport.local_identity()
    if server != reference["model"] or server["model_alias"] != "coder":
        raise ValueError("unexpected model")
    profiles = Path(__file__).resolve().parent / "turn_profiles"
    probe = out / "probe.json"
    if not probe.exists():
        c.write(probe, delivery_probe(out / "probe"))
    tasks = {t["id"]: t for t in [*plan["tasks"], c.read(probe)]}
    for name in TASKS:
        if not c.read(source / "controls" / name / "results.json")["qualified"]:
            raise ValueError("missing grader controls")
    arms = dict(
        control={},
        copy={},
        small={"edit_reserve_tokens": 565},
        reserve={"edit_reserve_tokens": 804},
        smoke={"edit_reserve_tokens": 16384},
        recovery={"retain_restart_reads": True},
        timing={},
    )
    filenames = dict(
        small="edit-reserve-small", reserve="edit-reserve", recovery="restart-reads"
    )
    paths = {}
    for name, options in arms.items():
        spec = {"binary": str(binary.resolve())}
        if options:
            if name == "smoke":
                path = out / "smoke.toml"
                if not path.exists():
                    path.write_text("edit_reserve_tokens = 16384\n")
            else:
                path = profiles / (filenames[name] + ".toml")
            if tomllib.loads(path.read_text()) != options:
                raise ValueError("profile drift")
            spec["profile"] = str(path)
        paths[name] = c._arm(Path.cwd(), spec)
    schedule = slots() if mode == "reserve" else slots(TASKS, ("control", "recovery", "timing"))
    if mode == "correction":
        # Same pre-edit policy on both arms, including the 804-token reserve.
        paths["plain"] = paths["control"]
        paths["control"] = paths["copy"] = paths["checked"] = paths["reserve"]
        schedule = slots(TASKS, ("control", "copy", "checked"))
    if mode == "required":
        paths["plain"] = paths["control"]
        paths["control"] = paths["copy"] = paths["reserve"]
        profile = profiles / "required-edit.toml"
        if tomllib.loads(profile.read_text()) != {"edit_reserve_tokens": 804, "require_edit": True}:
            raise ValueError("unexpected required edit profile")
        paths["checked"] = c._arm(Path.cwd(), dict(binary=str(binary.resolve()), profile=str(profile)))
        schedule = slots(TASKS, ("control", "copy", "checked"))
    if mode == "focused":
        schedule = configure_focused(paths, reference_binary)
    elif reference_binary is not None:
        raise ValueError("reference binary is for focused mode only")
    probes = [
        dict(task="probe", arm=a, block=0, key=f"probe.{a}")
        for a in ("plain" if mode in ("correction", "focused", "required") else "control", "smoke")
    ]
    manifest = dict(
        scope="local development only",
        mode=mode,
        verified_local=True,
        panel_test_seconds=60,
        last_shell_reserve={"timing": 2},
        check_correction={
            "required": ["control", "copy", "checked"],
            "focused": ["control", "checked"],
            "correction": ["checked"],
        }.get(mode, []),
        schedule=schedule,
        probes=probes,
        baseline=c.fingerprint(reference),
        model=server,
        model_digest=reference["revision"],
        control_qualification=c.fingerprint(c.read(source / "qualification.json")),
        plan=c.fingerprint(plan),
        probe=tasks["probe"],
        image=plan["image"],
        arms=paths,
        panel=plan["panel_hash"],
        seed=SEED,
        window=16384,
        fit_reserve=4096,
        effort="xhigh",
        solver_seconds=240,
        shell_seconds=60,
        retries=0,
        concurrency=1,
        controller={
            str(p.relative_to(profiles.parent)): workers.digest(p)
            for p in [
                Path(__file__).resolve(),
                *(profiles.parent / "efficiency").glob("*.py"),
            ]
        },
        rule="Fewer missing and more passes than each control, retain each successful family and answered passes, no added wrong edits, safety violations or time and cost regressions. No promotion.",
    )
    if mode == "required":
        manifest["rule"] = (
            "Every eligible attempt must deliver an authorized content change. "
            "Compare independent passes and retained successes across all attempts. "
            "Keep safety, cost, latency and release decisions separate."
        )
    c.lock(out / "manifest.json", manifest)
    return dict(plan, delivery_metrics=True, verified_local=True, local_solver_seconds=240), tasks, manifest


def measurement(dest, row, mode="reserve"):
    trace = audit.lines(dest / "trace.jsonl")
    calls = [t for t in trace if t["source"] == "agent"]
    usage = audit.lines(dest / "usage.jsonl")
    if len(calls) != len(usage) or row["tokens"] != row["trace_tokens"]:
        raise ValueError("trace accounting mismatch")
    checks = [t for t in trace if t.get("extra", {}).get("public_check")]
    allowed = {"correction": ("checked",), "focused": ("control", "checked"),
               "required": ("control", "copy", "checked")}
    if checks and row["arm"] not in allowed.get(mode, ()):
        raise ValueError("unexpected public check")
    info = dict(
        public_checks=len(checks),
        restarts=sum(bool(t.get("extra", {}).get("context_restart")) for t in trace),
        first_read=None,
        first_attempt=None,
        first_diff=None,
        repeated_reads=0,
        last_check_gap=None,
        last_answer=None,
        changed_calls=0,
        steps=[],
    )
    focus = sum(bool(t.get("extra", {}).get("first_edit_retry")) for t in trace)
    if focus and (row["arm"] not in allowed.get(mode, ()) or focus > 1):
        raise ValueError("unexpected focused retry")
    if focus:
        info["first_edit_retry"] = True
    seen = set()
    recovered = False
    steps = [c.read(dest / f"step-{i}.json") for i in range(len(calls))]
    for i, (event, wire, step) in enumerate(zip(calls, usage, steps, strict=True)):
        phase = c.read(dest / f"phase-{i}.json")
        if (
            wire["reasoning_effort"] not in (("xhigh", "none") if checks or focus else ("xhigh",))
            or event["usage"]["prompt_tokens"] != wire["provider_prompt_tokens"]
            or event["usage"]["completion_tokens"] != wire["provider_completion_tokens"]
        ):
            raise ValueError("provider usage or effort drift")
        limit = wire.get("reasoning_budget_tokens")
        if step["requested_reasoning"] is not None and limit is None:
            raise ValueError("missing budget on wire")
        if limit is not None:
            info["changed_calls"] += 1
            eligible = ("reserve", "small", "smoke")
            if mode in ("correction", "focused", "required"):
                eligible = ("control", "copy", "checked", "smoke")
            if row["arm"] not in eligible:
                raise ValueError("unplanned budget")
            reserve = {"small": 565, "smoke": 16384}.get(row["arm"], 804)
            expected = max(0, wire["reserved_output_tokens"] - reserve)
            if mode == "required" and row["arm"] == "checked" and step["requested_reasoning"] == 0:
                forced = step.get("forced_tools")
                if forced == ["read"]:
                    expected = 0
                elif (not recovered and i and forced in (["edit"], ["edit", "write"])
                      and info["steps"][-1]["finish"] == "length"
                      and info["steps"][-1]["tool_chunks"]
                      and "edit" in steps[i-1].get("forced_tools", [])):
                    expected = 0
                    recovered = True
                    info["cutoff_recovery"] = True
            if limit != expected:
                raise ValueError("wrong reasoning ceiling")
        if step["changes"] and info["first_diff"] is None:
            info["first_diff"] = step["requested"]
        tools = event.get("tool_calls", [])
        obs = {o["call_id"]: o for o in event.get("observations", [])}
        actions = []
        for t in tools:
            name, args = t["name"], t["arguments"]
            result = obs.get(t["id"], {})
            bad = t["id"] in event.get("extra", {}).get("tool_errors", [])
            if name in ("read", "read_file") and result and not bad:
                if info["first_read"] is None:
                    info["first_read"] = phase["received"]
                path = args.get("path")
                info["repeated_reads"] += int(path in seen)
                seen.add(path)
            if (
                name in ("edit", "write", "edit_file", "write_file")
                and info["first_attempt"] is None
            ):
                info["first_attempt"] = phase["received"]
            if name in ("run_shell", "shell", "run_gates") and i + 1 < len(steps):
                # Includes scheduling, observation delivery and the next prompt count.
                info["last_check_gap"] = round(
                    steps[i + 1]["requested"] - phase["received"], 4
                )
            actions.append(
                dict(
                    name=name,
                    error=bool(bad),
                    id=t["id"],
                    rejection=result.get("content", "")[:200] if bad else None,
                )
            )
        if not tools and i == len(calls) - 1:
            info["last_answer"] = wire["latency_ms"] / 1000
        info["steps"].append(
            dict(
                phase,
                actions=actions,
                changes=step["changes"],
                requested=wire["requested_output_tokens"],
                output=wire["reserved_output_tokens"],
                generated=wire["provider_completion_tokens"],
                input=wire["provider_prompt_tokens"],
                omitted=wire["omitted_messages"],
                reasoning=limit,
                tools=wire["active_tool_count"],
            )
        )
    if row["edits"] and info["first_diff"] is None:
        info["first_diff"] = row["solver_seconds"]
    return info


def check_probes(rows):
    first, second = rows
    if not all(r["passed"] and r["edits"] for r in rows):
        return "probe did not submit two verified edits"

    def edit_phase(r):
        return next(
            (
                p
                for p in r["metrics"]["steps"]
                if any(
                    a["name"] in ("edit", "edit_file", "write", "write_file")
                    for a in p["actions"]
                )
            ),
            None,
        )

    a, b = edit_phase(first), edit_phase(second)
    if not a or not b or a["reasoning"] is not None or b["reasoning"] != 0:
        return "probe did not exercise ceiling at edit"
    if (
        not a["reasoning_chars"]
        or b["reasoning_chars"]
        or not b["tool_chunks"]
        or b["generated"] >= b["output"]
    ):
        return "phase transition unverified"
    return None


def execute(source, baseline, binary, out, mode="reserve", preflight=False, reference_binary=None):
    out.mkdir(exist_ok=True)
    plan, tasks, m = inputs(source, baseline, binary, out, mode, reference_binary)
    if preflight:
        print("Preflight", c.fingerprint(m), len(m["schedule"]))
        return
    if c.read(baseline / "progress.json")["state"] != "complete":
        raise ValueError("baseline still active or held")
    rows, seen = [], set()
    jobs = m["probes"] + m["schedule"]

    def save(state, reason=None):
        c.write(
            out / "status.json",
            dict(
                state=state,
                reason=reason,
                updated=time.time(),
                manifest=c.fingerprint(m),
                rows=rows,
                unrun=jobs[len(rows) :],
            ),
        )

    try:
        for slot in jobs:
            dest = out / slot["key"]
            if not dest.exists():
                if (
                    transport.local_identity() != m["model"]
                    or shutil.disk_usage(out).free < 1024**3
                ):
                    raise ValueError("service or storage hold")
                save("running")
            arm_plan = dict(plan, binary=m["arms"][slot["arm"]])
            if slot["arm"] in m["check_correction"]:
                arm_plan["check_correction"] = True
            if slot["arm"] == "timing":
                arm_plan["last_shell_reserve"] = m["last_shell_reserve"]["timing"]
            row = run.run_one(
                tasks[slot["task"]], arm_plan, slot, dest, "local", None, 240, seen
            )
            rows.append(row)
            print(
                slot["key"],
                row["status"],
                row.get("seconds"),
                row.get("reason"),
                flush=True,
            )
            if row["status"] not in audit.GRADES:
                raise ValueError("incomplete trial")
            row["metrics"] = measurement(dest, row, mode)
            if len(rows) == 2 and (reason := check_probes(rows)):
                raise ValueError(reason)
        save("complete")
    except BaseException as exc:
        save("held", str(exc)[:200])
        raise


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for arg in ("source", "baseline", "binary", "out"):
        p.add_argument(arg, type=Path)
    p.add_argument("--preflight", action="store_true")
    p.add_argument("--reference-binary",type=Path)
    p.add_argument("--mode", choices=("reserve", "followup", "correction", "focused", "required"), default="reserve")
    a = p.parse_args()
    if os.environ.get("CODEBOX_EVAL_DESKTOP") != "1":
        p.error("requires isolated desktop evaluator")
    with (Path.home() / "runs/desktop.lock").open("a") as lock:
        if not a.preflight:
            fcntl.flock(lock, fcntl.LOCK_EX)
        execute(**vars(a))
