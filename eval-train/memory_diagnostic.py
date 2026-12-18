"""One exposed development check for a repair alternating between two known states."""

from pathlib import Path
import sys
from luna import cli_study, cli_host, completion, contract_review
from paired import delivery
from promotion.common import read, write, digest, fingerprint
import review_recovery as rr
import retained_review as prior
import behavior_memory


class Review(prior.Retain):
    def observe(self):
        self.memory = behavior_memory.BehaviorMemory(self.base, self.task["editable"], self.checks)
        _, old = self.memory.observe(read(self.source / "request-1.json"))
        current, now = self.memory.observe(read(self.source / "request-2.json"))
        if [r["status"] for r in old["results"]] != ["mismatch", "observed"] or [
            r["status"] for r in now["results"]
        ] != ["observed", "mismatch"]:
            raise ValueError("missing observed tradeoff")
        self.first = current, now
        return dict(first=old, current=now, sent=fingerprint(current))

    def call(self, req, timeout, checker):
        i = self.index
        self.index += 1
        if i <= 2 and req != read(self.source / f"request-{i}.json"):
            raise ValueError("changing replay")
        if i < 2:
            return rr.stub(req, read(self.source / f"cli-{i}.json")["answer"])
        if self.calls >= rr.CALLS or self.cost >= rr.LIMIT or timeout < 20:
            raise cli_study.DispatchRefused("memory limit")
        active, summary = self.first if i == 2 else self.memory.observe(req)
        dest = self.out / f"provider-{self.calls}"
        dest.mkdir()
        write(dest / "request.json", active)
        write(
            dest / "reservation.json",
            dict(prior=self.cost, request=fingerprint(active), notice=summary),
        )
        response = self.host.call(active, min(95, timeout - 17), checker)
        response["requested_state"] = active["repair_state"]
        write(dest / "reply.json", response)
        charge = cli_study.usage(response)
        ops = rr.approved_actions(response, self.task, active["files"])
        delivery.audit_step(self.task, self.base, active, response, i, False)
        if (
            not charge["response_id"]
            or charge["response_id"] in self.ids
            or cli_host.active_profile(active, "recheck")
            != response.get("repair_profile", "control")
        ):
            raise ValueError("charge identity drift")
        self.ids.add(charge["response_id"])
        self.calls += 1
        self.cost += charge["provider_prompt_tokens"] + charge["provider_completion_tokens"]
        self.operations.append(ops)
        write(dest / "receipt.json", dict(usage=charge, ops=ops, reply=fingerprint(response)))
        return response


def run(root, study, out, lock, token=None):
    evidence, source, base, checks, plan, task = prior.proof(root, study, lock)
    dest = out / "review"
    broker = Review(source, base, checks, task, None, dest)
    evidence.update(
        memory=digest(Path(behavior_memory.__file__)),
        runner=digest(Path(__file__)),
        design=digest(rr.HERE / "guide/behavior-memory.md"),
        observation=broker.observe(),
    )
    if token is None:
        out.mkdir()
        write(out / "plan.json", evidence)
        print(fingerprint(evidence))
        return
    if read(out / "plan.json") != evidence or fingerprint(evidence) != token:
        raise ValueError("changed study")
    broker.host = cli_study.Broker()
    if broker.host.info != plan["cli"]:
        raise ValueError("host drift")
    dest.mkdir()
    row = cli_study.trial(dict(plan, token_cap=rr.LIMIT + 4), task, "new", dest, 180, broker)
    write(dest / "outcome.json", row)
    if row["tokens"] != broker.cost + 4 or broker.cost > rr.LIMIT:
        raise ValueError("charge mismatch")
    verified = completion.assess(task["id"], row, dest, plan["image"])["verified_delivery"]
    saved = prior.read_public(dest / "submission")
    results = [
        [contract_review.check(plan["image"], saved, spec)["status"] for spec in checks]
        for _ in range(2)
    ]
    if results[0] != results[1]:
        raise ValueError("unstable checks")
    novel = all(saved != read(source / f"request-{i}.json")["files"] for i in (1, 2))
    verdict = behavior_memory.retention_verdict(
        verified,
        results[0],
        results[1],
        [
            [x["status"] for x in evidence["observation"][v]["results"]]
            for v in ("first", "current")
        ],
    )
    result = dict(
        retention=verdict,
        verified=verified,
        handoff=row["handoff"],
        novel=novel,
        checks=results,
        lock=token,
        recovered=novel and verdict["accepted"],
        calls=broker.calls,
        tokens=broker.cost,
        ops=broker.operations,
        search=False,
        production=False,
    )
    write(out / "summary.json", result)
    cli_study.send(dict(progress=result))


if __name__ == "__main__":
    run(*map(Path, sys.argv[1:4]), *sys.argv[4:])
