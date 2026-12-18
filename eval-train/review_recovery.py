"""Paired development follow-up on exposed public repairs. No search or release authority."""

import json
import sys
import time
from pathlib import Path

from eval_suite import workers
from luna import cli_study, cli_host, completion, contract_review, public_review
from paired import delivery
from promotion.common import read, write, digest, fingerprint
from rrsi import qualification, transport
from simulate_evaluation import review

HERE = Path(__file__).resolve().parent
EXAMPLES = HERE / "tests/fixtures/public_review"
PROTOCOL = HERE / "guide/review-recovery.md"
CASES = ("frame_clock.2", "figure_chain.1", "onset_delay.0", "span_group.1", "frame_clock.1")
LIMIT = 90000
TOTAL = 450000
CALLS = 3
SUFFIX = "Supplementary public example failed on the current edit."


def initial(root, case):
    return read(root / "trials" / (case + ".new") / "cli-0.json")["answer"]


def stub(req, answer):
    # The archived action is a fixed input. Do not charge its old provider ID again.
    return dict(
        events=[
            dict(type="thread.started", thread_id="offline-initial"),
            dict(
                type="turn.completed",
                usage=dict(input_tokens=1, cached_input_tokens=0, output_tokens=1),
            ),
        ],
        answer=answer,
        repair_state=req["repair_state"],
        exit=0,
        seconds=0,
        empty_operations=not json.loads(answer)["tool_calls"],
    )


def public_example(task):
    files = Path(task["folder"]) / "workspace"
    original = {k: (files / k).read_text() for k in workers.files(files)}
    name = task["id"]
    spec = dict(
        workspace=fingerprint(original),
        source=(EXAMPLES / (name + ".cpp")).read_text(),
        failures=read(EXAMPLES / "labels.json")[name],
    )
    contract_review.validate(spec)
    return original, spec


def settings(root, info):
    if (
        digest(root / "paired.json") != qualification.INPUTS["protocol"]
        or digest(root / "paired-ledger.json") != qualification.INPUTS["ledger"]
    ):
        raise ValueError("historical study changed")
    plan = read(root / "paired.json")
    if (
        plan["image"] != public_review.IMAGE
        or plan["delivery"] != "state-aware"
        or digest(Path(plan["binary"]["binary"])) != plan["binary"]["sha256"]
        or info.get("repair_profile") != "recheck"
        or info["host_sha256"] != cli_host.host_digest()
    ):
        raise ValueError("unexpected diagnostic identity")
    tasks = {t["id"]: t for t in plan["tasks"] if t["id"] in {c.split(".")[0] for c in CASES}}
    if review(dict(tasks=list(tasks.values())))["development_overlap"] or any(
        t["split"] != "evolve" for t in tasks.values()
    ):
        raise ValueError("qualified development tasks only")
    return dict(
        plan, cli=info, scope="exposed post-edit development diagnostic", token_cap=LIMIT + 2
    ), tasks


def versions(root, info):
    plan, tasks = settings(root, info)
    return dict(
        cli=info,
        controller=transport.version(),
        program=digest(Path(__file__)),
        reconciliation=digest(HERE / "recovery_receipts.py"),
        protocol=digest(PROTOCOL),
        cases=list(CASES),
        initial=[fingerprint(initial(root, k)) for k in CASES],
        public={k: fingerprint(public_example(t)) for k, t in tasks.items()},
        binary=plan["binary"]["sha256"],
        image=plan["image"],
        budget=[CALLS, LIMIT, TOTAL],
        mode="paired review diagnostic",
        search=False,
        production=False,
    )


def approved_actions(result, task, files):
    if result.get("error") or result.get("malformed_action") or result.get("exit") != 0:
        raise ValueError("bad provider receipt")
    answer = json.loads(result["answer"])
    for action in answer["tool_calls"]:
        name, args = action["name"], action["arguments"]
        if name == "read" and args.get("path") in files:
            continue
        if name in ("write", "edit") and args.get("path") in task["editable"]:
            continue
        if name == "shell" and args == {"command": "sh check.sh"}:
            continue
        if name == "run_gates" and args == {}:
            continue
        raise ValueError("unexpected worker operation")
    return [v["name"] for v in answer["tool_calls"]]


class Window:
    def __init__(self, root, case, task, out, arm, budget, host=None, lock=None):
        self.root, self.case, self.task, self.out, self.arm = root, case, task, out, arm
        self.budget, self.host, self.lock = budget, host, lock
        self.base, self.example = public_example(task)
        self.step = 0
        self.tokens = 0
        self.messages = []
        self.operations = []
        self.snapshot = None

    def call(self, req, timeout, check):
        self.step += 1
        if self.step == 1:
            if req["files"] != self.base:
                raise ValueError("wrong public starter")
            return stub(req, initial(self.root, self.case))
        first = self.step == 2
        actual = req
        if first:
            self.snapshot = fingerprint(req)
            if not public_review.eligible(req):
                raise ValueError("no green public check")
            original = {k: self.base[k] for k in self.task["editable"]}
            prompted, result = contract_review.review(
                req, self.base, original, public_review.IMAGE, 15, self.example
            )
            expected = "observed" if self.case == "frame_clock.1" else "mismatch"
            if not result or result["status"] != expected:
                raise ValueError("example changed")
            write(self.out / "review.json", result)
            if self.arm == "notice":
                actual = prompted
            self.pair = dict(
                snapshot=self.snapshot,
                notice=fingerprint(prompted),
                profile=cli_host.active_profile(req, "recheck"),
            )
            if self.pair["profile"] != cli_host.active_profile(prompted, "recheck"):
                raise ValueError("changed profile")
            if self.lock is not None and self.pair != self.lock:
                raise ValueError("snapshot drift")
        if self.host is None:
            return stub(
                req,
                json.dumps(
                    dict(text="The saved edit passed the public example only.", tool_calls=[])
                ),
            )
        if (
            self.budget["calls"] >= len(CASES) * 2 * CALLS
            or self.budget["tokens"] >= TOTAL
            or self.step - 1 > CALLS
            or self.tokens >= LIMIT
            or timeout < 5
            or time.monotonic() > self.budget["deadline"]
        ):
            raise cli_study.DispatchRefused("recovery diagnostic stop")
        dest = self.out / ("fresh-" + str(self.step - 1))
        dest.mkdir()
        write(dest / "request.json", actual)
        write(dest / "reserved.json", dict(request=fingerprint(actual), prior=self.tokens))
        self.budget["calls"] += 1
        start = time.monotonic()
        response = self.host.call(actual, min(timeout - 1, 100), check)
        response["requested_state"] = actual["repair_state"]
        write(dest / "reply.json", response)
        u = cli_study.usage(response)
        if not u["response_id"] or u["response_id"] in self.budget["ids"]:
            raise ValueError("repeated response")
        self.budget["ids"].add(u["response_id"])
        cost = u["provider_prompt_tokens"] + u["provider_completion_tokens"]
        self.tokens += cost
        self.budget["tokens"] += cost
        ops = approved_actions(response, self.task, actual["files"])
        delivery.audit_step(self.task, self.base, actual, response, self.step - 1, False)
        write(
            dest / "receipt.json",
            dict(usage=u, ops=ops, elapsed=time.monotonic() - start, reply=fingerprint(response)),
        )
        self.operations.append(ops)
        self.messages.append(SUFFIX in actual["prompt"])
        return response


def trial(plan, window):
    window.out.mkdir()
    row = cli_study.trial(plan, window.task, "new", window.out, 180, window)
    write(window.out / "outcome.json", row)
    if window.host and (
        row["tokens"] != window.tokens + 2
        or window.tokens > LIMIT
        or window.budget["tokens"] > TOTAL
    ):
        raise ValueError("charge mismatch or cap")
    if row["status"] == "invalid" and window.host:
        # A locally refused request has no final submission. Verify the exact
        # stop and every earlier charge before considering another slot.
        from recovery_receipts import reconcile

        stop = reconcile(
            window.root,
            window.out,
            window.case,
            window.arm,
            {"states": {window.case: window.lock}},
            window.task,
            set(),
        )
        if stop["status"] != "invalid" or stop["tokens"] != window.tokens:
            raise ValueError("unreconciled stop")
        write(window.out / "closed.json", stop)
        return stop
    grade = completion.assess(window.task["id"], row, window.out, plan["image"])
    snapshot = read(window.out / "request-1.json")["files"]
    submitted = {k: (window.out / "submission" / k).read_text() for k in snapshot}
    verified = contract_review.check(plan["image"], submitted, window.example)
    result = dict(
        case=window.case,
        arm=window.arm,
        snapshot=window.snapshot,
        behavior=verified["status"],
        passed=grade["verified_delivery"],
        functional=row["status"],
        handoff=row["handoff"],
        changed=submitted != snapshot,
        calls=len(window.operations),
        tokens=window.tokens,
        ops=window.operations,
        notices=sum(window.messages),
        seconds=row["seconds"],
        digest=fingerprint(submitted),
    )
    write(window.out / "delivery.json", result)
    return result


def freeze(root, out, info):
    plan, tasks = settings(root, info)
    proof = versions(root, info)
    out.mkdir()
    write(out / "frozen.json", proof)
    states = {}
    for case in CASES:
        task = tasks[case.split(".")[0]]
        w = Window(root, case, task, out / case, "prepare", {})
        result = trial(plan, w)
        if result["functional"] != ("pass" if case == "frame_clock.1" else "fail"):
            raise ValueError("inconsistent historical behavior")
        states[case] = w.pair
    manifest = dict(
        proof=proof,
        states=states,
        order=[
            [case, arm]
            for i, case in enumerate(CASES)
            for arm in (("ordinary", "notice") if i % 2 == 0 else ("notice", "ordinary"))
        ],
    )
    write(out / "locked.json", manifest)
    print(json.dumps(dict(lock=fingerprint(manifest), states=states)))


def execute(root, out, token):
    host = cli_study.Broker()
    manifest = read(out / "locked.json")
    if fingerprint(manifest) != token or manifest["proof"] != versions(root, host.info):
        raise ValueError("protocol drift")
    plan, tasks = settings(root, host.info)
    live = out / "matched"
    live.mkdir()
    budget = dict(calls=0, tokens=0, deadline=time.monotonic() + 1200, ids=set())
    rows = []
    for case, arm in manifest["order"]:
        task = tasks[case.split(".")[0]]
        w = Window(
            root, case, task, live / (case + "-" + arm), arm, budget, host, manifest["states"][case]
        )
        result = trial(plan, w)
        rows.append(result)
        cli_study.send(dict(progress=result))
    write(
        live / "results.json",
        dict(
            rows=rows,
            lock=token,
            calls=budget["calls"],
            tokens=budget["tokens"],
            search=False,
            production=False,
            scope="exposed fixed starting edits only",
        ),
    )


if __name__ == "__main__":
    action, root, out = sys.argv[1:4]
    if action == "freeze":
        freeze(Path(root), Path(out), json.load(sys.stdin))
    elif action == "matched":
        execute(Path(root), Path(out), sys.argv[4])
    else:
        raise SystemExit("unsupported operation")
