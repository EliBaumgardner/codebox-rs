"""Read-only source and usage audit. No provider requests or eligibility decisions."""

from pathlib import Path
import sys
from promotion.common import read, write, fingerprint, digest
from paired import delivery
from luna import cli_study, cli_host, completion, contract_review
from recovery_checks import read_public, lifetime_spec
from recovery_receipts import verify
from behavior_memory import assessment, retention_verdict
import review_recovery as rr


def audit(root, study, lock, out):
    start = study / "diagnostic"
    main, seen = verify(root, start, lock, start / "untouched")
    if main != read(start / "untouched/verified.json") or main["remaining"]:
        raise ValueError("incomplete ledger")
    manifest = read(start / "locked.json")
    plan, tasks = rr.settings(root, manifest["proof"]["cli"])
    counts = dict(paired=main["tokens"])
    original = len(seen)
    supplemental = {}
    for name in ("retention", "witness", "memory"):
        folder = study / name
        summary = read(folder / ("fresh/report.json" if name == "retention" else "summary.json"))
        frozen = read(folder / ("frozen.json" if name == "retention" else "plan.json"))
        if summary["lock"] != fingerprint(frozen):
            raise ValueError("changed protocol")
        extra = 0
        cases = summary["results"] if name == "witness" else [dict(summary, case="frame_clock.2")]
        for result in cases:
            task = tasks[result["case"].split(".")[0]]
            base, first = rr.public_example(task)
            dest = folder / (
                "slots/" + result["case"]
                if name == "witness"
                else "fresh"
                if name == "retention"
                else "review"
            )
            raw = read(dest / ("outcome.json" if name == "memory" else "row.json"))
            n = result["calls"]
            if raw["calls"] != n + 2 or len(list(dest.glob("provider-*"))) != n:
                raise ValueError("unexpected calls")
            total = 0
            for i in range(n):
                d = dest / f"provider-{i}"
                sent = read(d / "request.json")
                receipt = read(d / "receipt.json")
                response = read(d / "reply.json")
                reserved = read(d / "reservation.json")
                charge = cli_study.usage(response)
                if (
                    reserved["request"] != fingerprint(sent)
                    or reserved["prior"] != total
                    or charge != receipt["usage"]
                    or receipt["ops"] != rr.approved_actions(response, task, sent["files"])
                    or receipt["reply"] != fingerprint(response)
                    or response != read(dest / f"cli-{i + 2}.json")
                    or charge["response_id"] in seen
                    or response.get("repair_profile", "control")
                    != cli_host.active_profile(sent, "recheck")
                ):
                    raise ValueError("inconsistent charge")
                delivery.audit_step(task, base, sent, response, i + 2, False)
                seen.add(charge["response_id"])
                total += charge["provider_prompt_tokens"] + charge["provider_completion_tokens"]
            if total != result["tokens"] or raw["tokens"] != total + 4:
                raise ValueError("mismatched raw spend")
            extra += total
            if raw["status"] == "invalid":
                if read(dest / "refused.json")["status"] != "not_dispatched" or result["recovered"]:
                    raise ValueError("unknown handoff")
                continue
            ok = completion.assess(task["id"], raw, dest, plan["image"])["verified_delivery"]
            files = read_public(dest / "submission")
            specs = [first]
            if task["id"] == "frame_clock":
                specs.append(lifetime_spec(task))
            outcomes = [
                [contract_review.check(plan["image"], files, spec)["status"] for spec in specs]
                for _ in range(2)
            ]
            supplemental[name + "/" + result["case"]] = retention_verdict(ok, *outcomes)
            if result["recovered"] and not supplemental[name + "/" + result["case"]]["accepted"]:
                raise ValueError("unreproduced recovery")
        counts[name] = extra
    history = read(study / "memory/plan.json")["observation"]
    records = [history[s]["results"] for s in ("first", "current")]
    final = read(study / "memory/review/provider-1/reservation.json")["notice"]
    cycle = assessment(records, final["results"])
    if (
        not cycle["repeated"]
        or cycle["lost"] != [1]
        or final["snapshot"] == history["first"]["snapshot"]
    ):
        raise ValueError("unexpected feedback history")
    result = dict(
        live_search=False,
        production=False,
        paired_calls=original,
        total_calls=len(seen),
        tokens=counts,
        total_tokens=sum(counts.values()),
        supplemental=supplemental,
        changed_source_cycle=cycle,
        source=digest(Path(__file__)),
        lock=lock,
    )
    write(out, result)
    print(result)


if __name__ == "__main__":
    audit(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3], Path(sys.argv[4]))
