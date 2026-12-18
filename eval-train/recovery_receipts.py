"""Verify every submitted work order and native result, including explicit cap stops."""

import json
from pathlib import Path
import sys
import time
from promotion.common import read, write, digest, fingerprint
from eval_suite import campaign, workers
from luna import cli_host, cli_study, completion, contract_review
from paired import delivery
import review_recovery as run


def reconcile(root, folder, case, arm, manifest, task, seen):
    row = read(folder / "outcome.json")
    history = [json.loads(x) for x in (folder / "usage.jsonl").read_text().splitlines()]
    initial = read(folder / "cli-0.json")
    if (
        initial["answer"] != run.initial(root, case)
        or history[0]["response_id"] != "offline-initial"
    ):
        raise ValueError("starting edit changed")
    n = len(history) - 1
    if (
        not 1 <= n <= run.CALLS
        or len(list(folder.glob("fresh-*"))) != n
        or len(list(folder.glob("cli-*.json"))) != n + 1
    ):
        raise ValueError("unsettled dispatch")
    base, spec = run.public_example(task)
    totals = 0
    cached = 0
    ops = []
    snap = manifest["states"][case]
    for i, h in enumerate(history[1:], 1):
        path = folder / f"fresh-{i}"
        req = read(path / "request.json")
        original = read(folder / f"request-{i}.json")
        if i == 1:
            if (
                fingerprint(original) != snap["snapshot"]
                or fingerprint(req) != snap["notice" if arm == "notice" else "snapshot"]
            ):
                raise ValueError("first exposure mismatch")
        elif original != req:
            raise ValueError("unexpected follow-up")
        reply = read(path / "reply.json")
        if reply != read(folder / f"cli-{i}.json") or h["request_digest"] != campaign.fingerprint(
            original
        ):
            raise ValueError("changed native receipt")
        if read(path / "reserved.json") != dict(request=fingerprint(req), prior=totals):
            raise ValueError("unbound dispatch")
        charge = cli_study.usage(reply)
        receipt = read(path / "receipt.json")
        op = run.approved_actions(reply, task, req["files"])
        if (
            receipt["usage"] != charge
            or receipt["reply"] != fingerprint(reply)
            or receipt["ops"] != op
            or not charge.items() <= h.items()
        ):
            raise ValueError("charge drift")
        if reply.get("repair_profile", "control") != cli_host.active_profile(req, "recheck"):
            raise ValueError("unexpected profile")
        delivery.audit_step(task, base, req, reply, i, False)
        key = charge["response_id"]
        if not key or key in seen:
            raise ValueError("duplicate response")
        seen.add(key)
        totals += charge["provider_prompt_tokens"] + charge["provider_completion_tokens"]
        cached += charge["cached_input"]
        ops.append(op)
    if (
        row["tokens"] != totals + 2
        or row["observed_tokens"] != totals + 2
        or row["calls"] != n + 1
        or totals > run.LIMIT
    ):
        raise ValueError("unreconciled usage")
    common = dict(
        case=case,
        arm=arm,
        tokens=totals,
        cached=cached,
        calls=n,
        ops=ops,
        advisory=arm == "notice" and snap["notice"] != snap["snapshot"],
        snapshot=snap["snapshot"],
    )
    if row["status"] == "invalid":
        if row["reason"] != "recovery diagnostic stop" or n != run.CALLS:
            raise ValueError("uncontrolled interruption")
        refused = read(folder / "refused.json")
        expected = dict(
            call=n + 1,
            observed_tokens=totals + 2,
            status="not_dispatched",
            request_digest=campaign.fingerprint(read(folder / f"request-{n + 1}.json")),
        )
        if (
            refused != expected
            or (folder / "delivery.json").exists()
            or len(list(folder.glob("request-*.json"))) != n + 2
        ):
            raise ValueError("unverified cap stop")
        return dict(
            common,
            status="invalid",
            passed=False,
            changed=None,
            behavior=None,
            handoff="call limit",
        )
    record = read(folder / "delivery.json")
    check = completion.assess(task["id"], row, folder, run.public_review.IMAGE)
    basefiles = read(folder / "request-1.json")["files"]
    files = {
        k: (folder / "submission" / k).read_text() for k in workers.files(folder / "submission")
    }
    if (
        record["digest"] != fingerprint(files)
        or record["changed"] != (files != basefiles)
        or record["passed"] != check["verified_delivery"]
        or record["tokens"] != totals
        or record["ops"] != ops
    ):
        raise ValueError("changed outcome")
    if record["behavior"] != contract_review.check(run.public_review.IMAGE, files, spec)["status"]:
        raise ValueError("supplement drift")
    return dict(
        common,
        status=row["status"],
        passed=record["passed"],
        behavior=record["behavior"],
        changed=record["changed"],
        handoff=row["handoff"],
    )


def verify(root, out, lock, continuation=None):
    manifest = read(out / "locked.json")
    if fingerprint(manifest) != lock or manifest["proof"] != run.versions(
        root, manifest["proof"]["cli"]
    ):
        raise ValueError("study changed")
    plan, tasks = run.settings(root, manifest["proof"]["cli"])
    seen = set()
    rows = []
    folders = [out / "matched"] + ([continuation] if continuation else [])
    slots = {p.name for f in folders for p in f.iterdir() if p.is_dir()}
    for case, arm in manifest["order"]:
        key = case + "-" + arm
        candidates = [f / key for f in folders if (f / key).exists()]
        if not candidates:
            break
        if len(candidates) != 1:
            raise ValueError("slot repeated")
        rows.append(
            reconcile(root, candidates[0], case, arm, manifest, tasks[case.split(".")[0]], seen)
        )
        slots.remove(key)
    total = sum(x["tokens"] for x in rows)
    if slots or total > run.TOTAL:
        raise ValueError("non-prefix or excess spend")
    return dict(
        lock=lock,
        rows=rows,
        tokens=total,
        calls=len(seen),
        remaining=len(manifest["order"]) - len(rows),
        search=False,
        production=False,
    ), seen


def complete(root, out, lock, host, deadline):
    folder = out / "untouched"
    token = read(out / "locked.json")
    report, ids = verify(root, out, lock)
    if (
        not report["rows"]
        or report["rows"][-1]["status"] != "invalid"
        or token["proof"]["cli"] != host.info
    ):
        raise ValueError("no reconciled stopping point")
    plan, tasks = run.settings(root, host.info)
    folder.mkdir()
    write(
        folder / "prefix.json",
        dict(ledger=report, deadline=deadline, protocol=digest(Path(__file__))),
    )
    budget = dict(
        tokens=report["tokens"],
        calls=len(ids),
        ids=ids,
        deadline=time.monotonic() + deadline - time.time(),
    )
    for case, arm in token["order"][len(report["rows"]) :]:
        if time.time() >= deadline or budget["tokens"] >= run.TOTAL:
            break
        task = tasks[case.split(".")[0]]
        w = run.Window(
            root, case, task, folder / (case + "-" + arm), arm, budget, host, token["states"][case]
        )
        try:
            result = run.trial(plan, w)
        except ValueError:
            result = reconcile(root, w.out, case, arm, token, task, set())
            if result["status"] != "invalid":
                raise
        cli_study.send(dict(progress=result))
    final, _ = verify(root, out, lock, folder)
    write(folder / "verified.json", final)


if __name__ == "__main__":
    op, root, out, lock = sys.argv[1:5]
    root, out = Path(root), Path(out)
    if op == "remaining":
        deadline = (out / "matched").stat().st_mtime
        # Start no later than the first reserved workspace creation.
        first = read(out / "locked.json")["order"][0]
        deadline = (
            min(
                deadline,
                (out / "matched" / "-".join(first) / "request-0.json").stat().st_mtime - 10,
            )
            + 1200
        )
        complete(root, out, lock, cli_study.Broker(), deadline)
    elif op == "check":
        other = out / "untouched"
        print(json.dumps(verify(root, out, lock, other if other.exists() else None)[0]))
    else:
        raise ValueError("unknown operation")
