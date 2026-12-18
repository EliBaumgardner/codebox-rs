"""Recover spend for every started slot, including a partially completed group."""

from pathlib import Path
import sys
from collections import Counter
from luna import cli_study
from promotion.common import digest, fingerprint, read, write
from eval_suite import campaign
from round_one import CAP, CALLS, N, SEED, schedule


def account(folder, ids):
    total = Counter()
    receipts = sorted(folder.glob("cli-*.json"))
    requests = list(folder.glob("request-*.json"))
    for i in range(len(receipts)):
        path = folder / f"cli-{i}.json"
        if not path.exists():
            raise ValueError("receipt gap")
        reply = read(path)
        if reply.get("error"):
            total["unknown"] += 1
            continue
        try:
            usage = cli_study.usage(reply)
        except (KeyError, TypeError, ValueError):
            total["unknown"] += 1
            continue
        if not usage["response_id"] or usage["response_id"] in ids:
            raise ValueError("invalid or duplicate response")
        ids.add(usage["response_id"])
        total.update(
            calls=1,
            input=usage["provider_prompt_tokens"],
            output=usage["provider_completion_tokens"],
            cached=usage["cached_input"],
        )
    if len(receipts) > len(requests):
        raise ValueError("unmatched provider reply")
    total["tokens"] = total["input"] + total["output"]
    pending = len(requests) - len(receipts)
    refused = folder / "refused.json"
    if refused.exists():
        i = len(receipts)
        if (
            pending != 1
            or total["unknown"]
            or read(refused)
            != dict(
                call=i,
                request_digest=campaign.fingerprint(read(folder / f"request-{i}.json")),
                observed_tokens=total["tokens"],
                status="not_dispatched",
            )
        ):
            raise ValueError("inconsistent pre-dispatch refusal")
        pending -= 1
        total["refused"] = 1
    total["unknown"] += pending
    return total


def summary(base):
    plan = read(base / "plan.json")
    proposal = read(base / "proposal/result.json")
    ids = set()
    ptotal = 0
    for label in ("hypothesis", "edit"):
        result = read(base / "proposal" / (label + ".json"))["response"]
        u = cli_study.usage(result)
        if u["response_id"] in ids or not u["response_id"]:
            raise ValueError("proposal accounting")
        ids.add(u["response_id"])
        ptotal += u["provider_prompt_tokens"] + u["provider_completion_tokens"]
    if ptotal != proposal["usage"]["proposer"]["tokens"]:
        raise ValueError("proposal ledger mismatch")
    out = base / "round"
    result = read(out / "result.json") if (out / "result.json").exists() else None
    total = Counter()
    records = {}
    if plan["schedule"] != schedule():
        raise ValueError("schedule mismatch")
    for group in plan["schedule"]:
        first = set()
        for slot in group:
            name = campaign._key(slot["arm"], slot["task"], slot["repeat"])
            dest = out / "trials" / name / "0"
            if not dest.exists():
                records[name] = dict(status="unstarted")
                continue
            if read(dest / "reserved.json") != slot:
                raise ValueError("reservation drift")
            bill = account(dest, ids)
            total.update(bill)
            row = (
                read(dest / "native.json") if (dest / "native.json").exists() else None
            )
            if row:
                first.add(
                    (
                        fingerprint(read(dest / "request-0.json")),
                        read(dest / "cli-0.json")["protocol_sha256"],
                    )
                )
            if row and (
                bill["tokens"] != row["tokens"]
                or bill["calls"] != row["calls"]
                or bill["unknown"]
                or bill["tokens"] > CAP
                or bill["calls"] > CALLS
            ):
                raise ValueError("native accounting mismatch")
            records[name] = dict(
                status=row["status"] if row else "interrupted", bill=bill
            )
        if result and len(first) != 1:
            raise ValueError("initial request drift")
    if result and (
        len(records) != N
        or total["unknown"]
        or total["tokens"] != result["usage"]["solver"]["tokens"]
        or total["calls"] != result["usage"]["solver"]["calls"]
        or result["advance"]
        or result["production"]
        or any(x["status"] in ("interrupted", "unstarted") for x in records.values())
    ):
        raise ValueError("unreconciled final report")
    return dict(
        state="completed" if result else "held",
        plan=fingerprint(plan),
        scope=plan["scope"],
        seed=SEED,
        schedule=plan["schedule"],
        source=plan["source"],
        worker=plan["image"],
        host=plan["solver"],
        reference=plan["release"],
        controller=plan["transport_digest"],
        builds=read(base / "builds.json"),
        child=read(base / "child/build.json"),
        proposal=proposal,
        scripted=read(base / "controls.json"),
        candidate_checks=read(base / "ready.json"),
        reference_tokens=plan["reference_tokens"],
        total_observed=ptotal + total["tokens"],
        solver=total,
        provider_ids=len(ids),
        records=records,
        result=result,
        reporter=digest(Path(__file__)),
    )


if __name__ == "__main__":
    data = summary(Path(sys.argv[1]))
    write(Path(sys.argv[2]), data)
    print(data["state"], data["solver"], data["total_observed"], fingerprint(data))
