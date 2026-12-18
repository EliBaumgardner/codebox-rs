"""Bounded retention checks on changed public snapshots. No changes to grading."""

import sys
from pathlib import Path
from promotion.common import fingerprint, read, write, digest
from luna import contract_review as check, public_review, cli_study, completion, cli_host
from paired import delivery
import review_recovery as rr
from recovery_checks import lifetime_spec, read_public

SPEC = Path(__file__).with_name("guide") / "repair-retention.md"


def assess(req, base, editable, checks, seen):
    if not public_review.eligible(req):
        return req, None
    files = req["files"]
    key = fingerprint(files)
    if key in seen:
        return req, None
    if files.keys() != base.keys() or any(files[k] != base[k] for k in base if k not in editable):
        raise ValueError("public workspace drift")
    if not 1 <= len(checks) <= 2:
        raise ValueError("unexpected retention suite")
    details = []
    for spec in checks:
        if spec["workspace"] != fingerprint(base):
            raise ValueError("changed public test")
        result = check.check(check.IMAGE, files, spec, seconds=10)
        if result["status"] not in ("observed", "mismatch"):
            raise ValueError("missing retention evidence")
        details.append(result)
    seen.add(key)
    failures = [x["finding"] for x in details if x["status"] == "mismatch"]
    notice = ""
    if failures:
        notice = (
            "\n\nSupplementary public example failed on the current edit. "
            + ". ".join(failures)
            + ". Preserve the behavior already checked. Verify the mismatch against the request. If it is a defect, correct the saved file with the permitted worker operations and rerun the public check. A successful original example does not check this behavior."
        )
    elif len(seen) > 1:
        notice = "\n\nThe supplementary public examples also passed on this saved edit. Report only the checks observed and their limits."
    return dict(req, prompt=req["prompt"] + notice), dict(snapshot=key, checks=details)


def proof(root, study, lock):
    manifest = read(study / "locked.json")
    if fingerprint(manifest) != lock or manifest["proof"] != rr.versions(
        root, manifest["proof"]["cli"]
    ):
        raise ValueError("changed historical run")
    plan, tasks = rr.settings(root, manifest["proof"]["cli"])
    task = tasks["frame_clock"]
    source = study / "matched" / "frame_clock.2-notice"
    base, prior = rr.public_example(task)
    new = lifetime_spec(task)
    keys = [
        digest(source / k)
        for k in ("cli-0.json", "cli-1.json", "request-0.json", "request-1.json", "request-2.json")
    ]
    evidence = dict(
        lock=lock,
        script=digest(Path(__file__)),
        protocol=digest(SPEC),
        inputs=keys,
        examples=fingerprint([prior, new]),
        cli=manifest["proof"]["cli"],
        max_responses=rr.CALLS,
        max_tokens=rr.LIMIT,
    )
    return evidence, source, base, [prior, new], plan, task


class Retain:
    def __init__(self, source, base, checks, task, host, out):
        self.source, self.base, self.checks, self.task = source, base, checks, task
        self.host, self.out = host, out
        self.seen = set()
        self.calls = self.cost = self.index = 0
        self.ids = set()
        self.operations = []

    def call(self, req, timeout, checker):
        k = self.index
        self.index += 1
        if k <= 2 and req != read(self.source / f"request-{k}.json"):
            raise ValueError("replayed request drift")
        if k < 2:
            return rr.stub(req, read(self.source / f"cli-{k}.json")["answer"])
        if self.calls >= rr.CALLS or self.cost >= rr.LIMIT or timeout < 25:
            raise cli_study.DispatchRefused("retention limit")
        active, summary = assess(req, self.base, self.task["editable"], self.checks, self.seen)
        if k == 2 and (
            summary is None or [x["status"] for x in summary["checks"]] != ["observed", "mismatch"]
        ):
            raise ValueError("expected prior success and new mismatch")
        if not self.host:
            return rr.stub(
                req, '{"text":"Recorded fixture. Public check completed.","tool_calls":[]}'
            )
        item = self.out / f"provider-{self.calls}"
        item.mkdir()
        write(item / "request.json", active)
        write(
            item / "reservation.json",
            dict(prior=self.cost, request=fingerprint(active), notice=summary),
        )
        result = self.host.call(active, min(95, timeout - 21), checker)
        result["requested_state"] = active["repair_state"]
        write(item / "reply.json", result)
        u = cli_study.usage(result)
        ops = rr.approved_actions(result, self.task, active["files"])
        delivery.audit_step(self.task, self.base, active, result, k, False)
        if (
            u["response_id"] in self.ids
            or not u["response_id"]
            or cli_host.active_profile(active, "recheck") != result.get("repair_profile", "control")
        ):
            raise ValueError("identity mismatch")
        self.ids.add(u["response_id"])
        self.cost += u["provider_prompt_tokens"] + u["provider_completion_tokens"]
        self.calls += 1
        self.operations.append(ops)
        write(item / "receipt.json", dict(usage=u, ops=ops, reply=fingerprint(result)))
        return result


def run(root, study, out, lock, token):
    evidence, source, base, checks, plan, task = proof(root, study, lock)
    if token is None:
        out.mkdir()
        write(out / "frozen.json", evidence)
        host = None
    else:
        if token != fingerprint(evidence) or evidence != read(out / "frozen.json"):
            raise ValueError("unmatched retention plan")
        if read(out / "dry" / "report.json")["end"] != ["observed", "mismatch"]:
            raise ValueError("failed preflight")
        host = cli_study.Broker()
        if host.info != evidence["cli"]:
            raise ValueError("host drift")
    dest = out / ("fresh" if host else "dry")
    dest.mkdir()
    broker = Retain(source, base, checks, task, host, dest)
    row = cli_study.trial(dict(plan, token_cap=rr.LIMIT + 4), task, "new", dest, 180, broker)
    write(dest / "row.json", row)
    grade = completion.assess(task["id"], row, dest, plan["image"])
    files = read_public(dest / "submission")
    pairs = [[check.check(check.IMAGE, files, test)["status"] for test in checks] for _ in range(2)]
    if (
        pairs[0] != pairs[1]
        or host
        and (row["tokens"] != broker.cost + 4 or broker.cost > rr.LIMIT)
    ):
        raise ValueError("retention or charge mismatch")
    changed = files != read(source / "request-2.json")["files"]
    report = dict(
        changed=changed,
        delivery=grade["verified_delivery"],
        handoff=row["handoff"],
        tokens=broker.cost,
        calls=broker.calls,
        operations=broker.operations,
        end=pairs[0],
        twice=True,
        submission=fingerprint(files),
        signed_release=False,
        production=False,
        search=False,
        lock=fingerprint(evidence),
    )
    report["recovered"] = bool(
        host and changed and report["delivery"] and pairs[0] == ["observed", "observed"]
    )
    write(dest / "report.json", report)
    if host:
        cli_study.send(dict(progress=report))
    else:
        print(report)


if __name__ == "__main__":
    run(*map(Path, sys.argv[1:4]), sys.argv[4], sys.argv[5] if len(sys.argv) == 6 else None)
