"""Regrade a held diagnostic without resuming, amending its journal, or buying more calls."""

from pathlib import Path
import json
import sys
from eval_suite import campaign, workers
from luna import cli_host, cli_study
from paired import delivery
from promotion.common import digest, fingerprint, read, write
from rrsi import lineage, transport
import round_one as pilot
import round_summary


def stopped(dest, plan, slot):
    hold = read(dest / "hold.json")
    task = next(t for t in plan["tasks"] if t["id"] == slot["task"])
    if (
        hold["status"] != "invalid"
        or hold["reason"] != "exhausted inference budget"
        or hold["calls"] != plan["calls_per_trial"]
        or hold["binary"] != plan["arms"][slot["arm"]]["sha256"]
    ):
        raise ValueError("unresolved interruption")
    workspace = Path(task["folder"]) / "workspace"
    original = {n: (workspace / n).read_text() for n in workers.files(workspace)}
    correction = False
    records = [json.loads(x) for x in (dest / "usage.jsonl").read_text().splitlines()]
    n = len(records)
    if (
        n != hold["calls"]
        or len(list(dest.glob("request-*.json"))) != n + 1
        or len(list(dest.glob("cli-*.json"))) != n
    ):
        raise ValueError("inconsistent call ceiling")
    tokens = 0
    for i, usage in enumerate(records):
        raw = read(dest / f"cli-{i}.json")
        req = read(dest / f"request-{i}.json")
        if (
            usage["request_digest"] != campaign.fingerprint(req)
            or not cli_study.usage(raw).items() <= usage.items()
            or raw.get("error")
            or raw["exit"]
            or raw.get("repair_profile", "control")
            != cli_host.active_profile(req, plan["cli"]["repair_profile"])
        ):
            raise ValueError("changed call")
        correction = delivery.audit_step(task, original, req, raw, i, correction)
        tokens += usage["provider_prompt_tokens"] + usage["provider_completion_tokens"]
    if tokens != hold["observed_tokens"] or tokens > plan["token_cap"] or correction:
        raise ValueError("unverified spend")
    return dict(
        status="invalid",
        holder=slot,
        reason=hold["reason"],
        calls=n,
        observed_tokens=tokens,
        unanswered_request=digest(dest / f"request-{n}.json"),
        original_tokens=hold["tokens"],
        receipt=fingerprint(workers.files(dest)),
    )


def reconcile(base, lock):
    raw = read(base / "plan.json")
    if fingerprint(raw) != lock or raw != pilot.manifest(
        raw["cli"], raw["release"], raw["target_families"]
    ):
        raise ValueError("changed manifest")
    data = round_summary.summary(base)
    plan = pilot.bind(raw)
    out = base / "round"
    if (
        data["result"] is not None
        or read(out / "frozen.json") != plan
        or fingerprint(plan) != read(base / "ready.json")["plan"]
    ):
        raise ValueError("not a matching held run")
    journal = lineage.Journal(out, plan)
    rows = []
    interrupted = []
    groups = 0
    for i, group in enumerate(plan["schedule"]):
        if journal.cursor == len(journal.rows):
            break

        def missing():
            raise ValueError("no dispatch permitted")

        ticket = journal.once(f"group-{i}/reserved", group, missing)
        batch = []
        for slot in group:
            dest = (
                out
                / "trials"
                / campaign._key(slot["arm"], slot["task"], slot["repeat"])
                / "0"
            )
            if (dest / "native.json").is_file():
                row = read(dest / "native.json")
                if any(row[k] != v for k, v in slot.items()):
                    raise ValueError("wrong slot")
                batch.append(row)
            else:
                interrupted.append(stopped(dest, plan, slot))
        ids = transport.audit(plan, out, batch)
        verified = [pilot.evidence(plan, row, out) for row in batch]
        rows.extend(verified)
        if journal.cursor == len(journal.rows):
            if not interrupted:
                raise ValueError("unsettled receipt")
            break
        paid = journal.once(f"group-{i}/receipt", ticket, missing)
        if (
            paid["result"] != batch
            or ids != paid["responses"]
            or interrupted
            or journal.once(f"checked-{i}", verified, missing) != verified
        ):
            raise ValueError("changed group")
        groups += 1
    if journal.cursor != len(journal.rows) or len(interrupted) != 1:
        raise ValueError("ambiguous hold")
    counts = {}
    for arm in pilot.ARMS:
        arm_rows = [r for r in rows if r["arm"] == arm]
        counts[arm] = dict(
            graded=len(arm_rows),
            verified=sum(r["verified_delivery"] for r in arm_rows),
            fail=sum(r["functional_grade"] == "fail" for r in arm_rows),
            incomplete_handoffs=sum(r["handoff"] != "answered" for r in arm_rows),
            tokens_graded=sum(r["tokens"] for r in arm_rows),
            compact=sum(r["compact_reviews"] for r in arm_rows),
        )
    if (
        sum(r["tokens"] for r in rows) + interrupted[0]["observed_tokens"]
        != data["solver"]["tokens"]
        or sum(r["calls"] for r in rows) + interrupted[0]["calls"]
        != data["solver"]["calls"]
    ):
        raise ValueError("unmatched spend")
    return dict(
        **data,
        rows=rows,
        counts=counts,
        interrupted=interrupted,
        unstarted=[k for k, v in data["records"].items() if v["status"] == "unstarted"],
        complete_groups=groups,
        chain=journal.chain,
        reconciler=digest(Path(__file__)),
        advance=False,
        parent="H0",
        production=False,
    )


if __name__ == "__main__":
    result = reconcile(pilot.ROOT, sys.argv[1])
    target = Path(sys.argv[2])
    if target.exists():
        if read(target) != result:
            raise ValueError("reconciliation drift")
    else:
        write(target, result)
    print(result["counts"], fingerprint(result))
