"""Local-only replay of the qualified Luna panel with a fresh, serial trial ledger."""

from collections import Counter
from pathlib import Path
import argparse
import fcntl
import os
import random
import shutil
import sys
import time
from efficiency import run, transport, prepare
from eval_suite import campaign as c, workers
from luna import protocol, report
from luna.__main__ import verified_controls


def freeze(source, revision, repeats, seconds):
    original = c.read(source / "plan.json")
    verified_controls(source, original)
    paired = c.read(source / "paired.json")
    if c.fingerprint(paired) != c.read(source / "summary.json")["digest"]:
        raise ValueError("historical plan mismatch")
    for key in ("tasks", "panel_hash", "image", "binary"):
        if original[key] != paired[key]:
            raise ValueError("baseline drift")
    current = protocol.freeze(
        Path(original["root"]),
        Path(original["binary"]["binary"]),
        original["image"],
        original["seed"],
        1,
    )
    protocol.check_frozen(current)
    for key in ("tasks", "panel_hash", "image", "binary"):
        if current[key] != paired[key]:
            raise ValueError("panel or executable changed")
    reference = [r for r in report.ledger(paired, source) if r["status"] != "unrun"]
    if len(reference) != 288 or any(
        r["status"] not in report.GRADES for r in reference
    ):
        raise ValueError("incomplete Luna evidence")
    scores = {}
    for t in current["tasks"]:
        scores[t["id"]] = {}
        for arm in ("old", "new"):
            group = [r for r in reference if r["arm"] == arm and r["task"] == t["id"]]
            if len(group) != 3:
                raise ValueError("incomplete reference")
            scores[t["id"]][arm] = sum(r["passed"] for r in group)
    rng = random.Random(current["seed"])
    slots = [dict(task="probe", arm="control", key="probe.control")]
    for i in range(repeats):
        names = sorted(scores)
        rng.shuffle(names)
        slots.extend(dict(task=t, arm="control", key=f"{t}.{i}") for t in names)
    server = transport.local_identity()
    if server["model_alias"] != "coder" or len(revision) != 64:
        raise ValueError("pin the local coder")
    meta = dict(
        reference=c.fingerprint(paired),
        local_plan=c.fingerprint(current),
        schedule=slots,
        binary=current["binary"],
        image=current["image"],
        panel=current["panel_hash"],
        model=server,
        revision=revision,
        effort="xhigh",
        local_solver_seconds=seconds,
        context_window=16384,
        reply_reserve=4096,
        retries=0,
        repeats=repeats,
        study_code={
            str(p): workers.digest(p)
            for p in [Path(__file__), *Path("efficiency").glob("*.py")]
        },
        luna=scores,
    )
    return dict(current, local_solver_seconds=seconds), meta


def publish(out, meta, rows, state):
    valid = [r for r in rows if r["task"] != "probe"]
    n = len(valid)
    counts = Counter(r["status"] for r in valid)
    total = 48 * meta["repeats"]
    answered = sum(r["passed"] and r.get("handoff") == "answered" for r in valid)
    spent = sum(r.get("observed_tokens", 0) for r in valid)
    c.write(
        out / "progress.json",
        dict(
            state=state,
            manifest=c.fingerprint(meta),
            updated=time.time(),
            completed=n,
            planned=total,
            counts=dict(counts),
            rows=rows,
            unrun=meta["schedule"][len(rows) :],
            observed=spent,
        ),
    )
    text = [
        "# Local coder and Luna on the same C++ repairs",
        "",
        f"**{state}**. Local coder xhigh recorded {n}/{total} assignments. One unscored delivery probe is excluded.",
        f"Passes {counts['pass']}, wrong edits {counts['fail']}, missing edits {counts['missing_edit']}, answered passes {answered}, timeouts {counts['timeout']}, other incomplete or invalid {n - sum(counts[k] for k in ('pass', 'fail', 'missing_edit', 'timeout'))}.",
        f"Observed local tokens {spent:,}. Incomplete usage is a lower bound.",
        "",
        f"Local deadline {meta['local_solver_seconds']} seconds. Luna Low used 240 seconds. The same executable and image ran with distinct model adapters, effort and context handling. The archived CLI adapter also supplied current workspace files. This is a workflow comparison. The new Rust read optimization was disabled.",
        "",
        "Luna results show verified passes in three draws per family. Local results include every reserved attempt. No incomplete block estimates a full-panel difference.",
        "",
        "| Family | Luna original | Luna state-aware | Local grades | Local handoffs |",
        "|---|---:|---:|---|---|",
    ]
    for name, score in sorted(meta["luna"].items()):
        group = [r for r in valid if r["task"] == name]
        text.append(
            f"| {name} | {score['old']}/3 | {score['new']}/3 | "
            + (", ".join(r["status"] for r in group) or "unrun")
            + " | "
            + (", ".join(r.get("handoff") or "unknown" for r in group) or "unrun")
            + " |"
        )
    if state == "complete" and n == total:
        text[6:6] = [
            f"All families. Local {counts['pass']}/{total} ({counts['pass'] / total:.1%}). Luna original {sum(t['old'] for t in meta['luna'].values())}/144. Luna state-aware {sum(t['new'] for t in meta['luna'].values())}/144.",
            "",
        ]
    tmp = out / "report.tmp"
    tmp.write_text("\n".join(text) + "\n")
    tmp.replace(out / "report.md")


def execute(source, out, revision, repeats, seconds):
    plan, m = freeze(source, revision, repeats, seconds)
    out.mkdir(exist_ok=True)
    c.lock(out / "manifest.json", m)
    if not (out / "probe.json").exists():
        c.write(out / "probe.json", prepare.probe(out / "probe"))
    tasks = {t["id"]: t for t in [*plan["tasks"], c.read(out / "probe.json")]}
    rows = []
    seen = set()
    try:
        for slot in m["schedule"]:
            dest = out / slot["key"]
            if not dest.exists():
                if (
                    shutil.disk_usage(out).free < 1024**3
                    or transport.local_identity() != m["model"]
                ):
                    raise ValueError("resource or model drift")
                publish(out, m, rows, "running")
            row = run.run_one(
                tasks[slot["task"]], plan, slot, dest, "local", None, seconds, seen
            )
            rows.append(row)
            print(
                slot["key"],
                row["status"],
                row.get("handoff"),
                row.get("seconds"),
                flush=True,
            )
            if row["status"] not in report.GRADES or (
                slot["task"] == "probe" and not row["passed"]
            ):
                publish(out, m, rows, "held")
                return 2
        publish(out, m, rows, "complete")
        return 0
    except BaseException:
        publish(out, m, rows, "held")
        raise


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("source", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--revision", required=True)
    p.add_argument("--repeats", type=int, choices=(1, 3), default=1)
    p.add_argument("--seconds", type=int, choices=(240, 600), default=240)
    p.add_argument("--preflight", action="store_true")
    a = p.parse_args()
    if os.environ.get("CODEBOX_EVAL_DESKTOP") != "1":
        p.error("requires evaluator desktop")
    with (Path.home() / "runs/desktop.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if a.preflight:
            _, m = freeze(a.source, a.revision, a.repeats, a.seconds)
            print(
                "Verified",
                len(m["schedule"]) - 1,
                "assignments and historical controls",
                c.fingerprint(m),
            )
        else:
            sys.exit(execute(a.source, a.out, a.revision, a.repeats, a.seconds))
