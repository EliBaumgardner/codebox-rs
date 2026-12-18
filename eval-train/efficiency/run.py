"""Run one finite diagnostic. Never dispatch a reserved slot a second time."""

import argparse
import fcntl
import os
import shutil
import sys
import time
from pathlib import Path
from eval_suite import campaign as c, workers
from luna import cli_study, protocol, report
from . import audit, prepare, transport


def frozen(root, track, identity):
    plan = c.read(root / "full.json")
    protocol.check_frozen(plan)
    ready = c.read(root / "ready.json")
    tasks = prepare.select(plan["tasks"], plan["seed"])
    if (
        c.fingerprint(plan) != ready["full"]
        or ready["selected"] != [t["id"] for t in tasks]
        or c.fingerprint(workers.files(root / "controls")) != ready["controls"]
    ):
        raise ValueError("qualification drift")
    for t in tasks:
        if not c.read(root / "controls" / t["id"] / "results.json")["qualified"]:
            raise ValueError("bad control")
    jobs = prepare.schedule(tasks, plan["seed"], track)
    manifest = dict(
        scope="diagnosis only",
        track=track,
        identity=identity,
        qualification=ready,
        code={p.name: workers.digest(p) for p in Path(__file__).parent.glob("*.py")},
        schedule=jobs,
        concurrency=1,
        timeout=240 if track == "luna" else 600,
        raw_reference=4200000 if track == "luna" else None,
        wall_limit=2700 if track == "luna" else None,
        seed=plan["seed"],
        image=plan["image"],
        binary=plan["binary"],
        effort="low" if track == "luna" else "xhigh",
        retries=0,
    )
    return plan, manifest, {t["id"]: t for t in [ready["probe"], *tasks]}


def stop(rows, track):
    if not rows:
        return None
    last = rows[-1]
    if last["status"] not in audit.GRADES or last.get("tokens") is None:
        return "invalid or incomplete evidence"
    if track == "luna" and (
        last["tokens"] > 200000 or sum(r["tokens"] for r in rows) >= 4200000
    ):
        return "reference hold"
    if last["task"] == "probe" and (
        not last["edits"] or (track == "luna" and not last["passed"])
    ):
        return "delivery probe failed"
    if (
        track == "local"
        and sum(
            r["task"] == last["task"] and r["status"] == "missing_edit" for r in rows
        )
        == 2
    ):
        return "repeated non-delivery"
    return None


def replay(dest, track, slot, task, seen):
    if not (dest / "receipt.json").is_file():
        return dict(slot, status="interrupted", tokens=None)
    if (
        report.evidence_hash(dest) != c.read(dest / "receipt.json")
        or c.read(dest / "reservation.json") != slot
    ):
        raise ValueError("trial drift")
    row = c.read(dest / "result.json")
    if any(row[k] != v for k, v in slot.items()):
        raise ValueError("slot drift")
    if row["status"] in audit.GRADES:
        metrics = audit.validate(task, dest, track, row, seen)
        if any(row[k] != v for k, v in metrics.items()):
            raise ValueError("accounting drift")
    return row


def run_one(task, plan, slot, dest, track, broker, remaining, seen):
    if dest.exists():
        return replay(dest, track, slot, task, seen)
    if c.fingerprint(workers.files(Path(task["folder"]))) != task["sha256"]:
        raise ValueError("task drift")
    dest.mkdir()
    c.write(dest / "reservation.json", slot)
    row = dict(slot, status="invalid", tokens=None, passed=False)
    try:
        result = (
            transport.local(plan, task, slot["arm"], dest)
            if track == "local"
            else transport.luna(plan, task, slot["arm"], dest, broker, remaining)
        )
        row.update(result)
        if row["status"] in audit.GRADES:
            row.update(audit.validate(task, dest, track, row, seen))
    except Exception as exc:
        row.update(
            status="invalid",
            passed=False,
            reason=f"{type(exc).__name__} {str(exc)[:160]}",
        )
    c.write(dest / "result.json", row)
    c.write(dest / "receipt.json", report.evidence_hash(dest))
    return row


def save(out, manifest, rows, state, reason=None):
    steps = manifest["schedule"]
    n = len(rows)
    spent = sum(r.get("observed_tokens", 0) for r in rows)
    pending = steps[n:]
    c.write(
        out / "status.json",
        dict(
            state=state,
            reason=reason,
            manifest=c.fingerprint(manifest),
            updated=time.time(),
            observed=spent,
            remaining_reference=manifest["raw_reference"] - spent
            if manifest["raw_reference"]
            else None,
            next=pending[0] if pending and state == "running" else None,
            unrun=pending,
            rows=rows,
        ),
    )


def drive(root, track, broker, identity):
    plan, m, tasks = frozen(root, track, identity)
    out = root / track
    out.mkdir(exist_ok=True)
    c.lock(out / "manifest.json", m)
    start = out / "started.json"
    if not start.exists():
        c.write(start, time.time())
    began = c.read(start)
    rows = []
    seen = set()
    try:
        for slot in m["schedule"]:
            dest = out / slot["key"]
            remaining = 2700 - (time.time() - began) if track == "luna" else 600
            if not dest.exists():
                if remaining <= 0:
                    return save(out, m, rows, "held", "wall limit")
                if shutil.disk_usage(out).free < 1024**3:
                    return save(out, m, rows, "held", "storage reserve")
                if (
                    track == "local"
                    and transport.local_identity() != identity["server"]
                ):
                    raise ValueError("model changed")
                save(out, m, rows, "running")
            row = run_one(
                tasks[slot["task"]], plan, slot, dest, track, broker, remaining, seen
            )
            rows.append(row)
            print(
                slot["key"],
                row["status"],
                row.get("tokens"),
                row.get("reason"),
                file=sys.stderr,
                flush=True,
            )
            reason = stop(rows, track)
            if reason:
                return save(out, m, rows, "held", reason)
        save(out, m, rows, "complete")
    except BaseException as exc:
        save(out, m, rows, "held", type(exc).__name__)
        raise


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("track", choices=prepare.ARMS)
    p.add_argument("--revision")
    a = p.parse_args()
    root = a.root.resolve()
    track = a.track
    with (root / (track + ".lock")).open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if track == "local":
            if (
                os.getenv("CODEBOX_EVAL_DESKTOP") != "1"
                or not a.revision
                or len(a.revision) != 64
            ):
                raise ValueError("pin local model")
            with (Path.home() / "runs/desktop.lock").open("a") as gpu:
                fcntl.flock(gpu, fcntl.LOCK_EX | fcntl.LOCK_NB)
                drive(
                    root,
                    track,
                    None,
                    dict(server=transport.local_identity(), sha256=a.revision),
                )
        else:
            broker = cli_study.Broker()
            if broker.info.get("protocol") != transport.version():
                raise ValueError("host mismatch")
            drive(
                root,
                track,
                broker,
                dict(
                    broker.info,
                    model=cli_study.MODEL,
                    speed="standard default requested",
                ),
            )
    if c.read(root / track / "status.json")["state"] != "complete":
        sys.exit(2)


if __name__ == "__main__":
    main()
