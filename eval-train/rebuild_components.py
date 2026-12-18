"""Native baseline and structured implementation on new development components."""

from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import json
import shutil
import sys
import tempfile
import time

from eval_suite import workers, campaign
from luna import cli_study, cli_host, completion, controller
from paired import delivery
from promotion.common import digest, read, write, fingerprint
from simulate_evaluation import review
import guarded_rebuild as g
import rebuild_fixtures

BASE = Path(__file__).resolve().parent


def public_only(task, root, tree, logs):
    return workers.grade(
        dict(image=g.public_review.IMAGE),
        dict(folder=str(root), test_command="sh check.sh", test_timeout_sec=30),
        tree,
        logs,
    )


def controls(t):
    folder = Path(t["folder"])
    public = folder / "workspace"
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        (work / "hidden").mkdir()
        checked = {}
        for kind in ("starter", "partial", "solution", "alternative"):
            tree = work / kind
            shutil.copytree(public, tree)
            if kind != "starter":
                shutil.copytree(folder / kind, tree, dirs_exist_ok=True)
            visible = public_only(t, work, tree, work / "visible.log")
            score = workers.grade(
                dict(image=g.public_review.IMAGE), t, tree, work / "independent.log"
            )
            if (visible, score) != dict(
                starter=("fail", "fail"),
                partial=("pass", "fail"),
                solution=("pass", "pass"),
                alternative=("pass", "pass"),
            )[kind]:
                raise ValueError(f"invalid {t['id']} {kind} {visible} {score}")
            if score == "pass" and "check completed" not in (work / "independent.log").read_text():
                raise ValueError("missing verification marker")
            checked[kind] = [visible, score]
        return checked


def stamp():
    return dict(
        base=g.identity(),
        driver=digest(Path(__file__)),
        fixtures=digest(Path(rebuild_fixtures.__file__)),
        design=digest(BASE / "guide/rebuild-components.md"),
    )


def prepare(root, out, info):
    plan, _, _ = g.inputs(root)
    out.mkdir()
    tasks = rebuild_fixtures.build(out / "panel")
    if review(dict(tasks=tasks))["development_overlap"]:
        raise ValueError("retired task")
    with ThreadPoolExecutor(max_workers=4) as pool:
        checks = list(pool.map(controls, tasks))
    if info["host_sha256"] != cli_host.host_digest() or info["repair_profile"] != "recheck":
        raise ValueError("host drift")
    manifest = dict(cli=info, binary=plan["binary"], tasks=tasks, checks=checks, versions=stamp())
    write(out / "manifest.json", manifest)
    print(fingerprint(manifest))


def candidate_request(task, base, reasons):
    req = g.draft(task, base, [], [], reasons)
    req["prompt"] = (
        "The native project's code rules prohibit code comments and conditional operators. Use named helpers for clarity. "
        + req["prompt"]
    )
    return req


class Meter:
    def __init__(self, host):
        self.host = host
        self.ids = set()
        self.tokens = 0

    def call(self, req, dest, limit):
        if self.tokens >= g.TOTAL or limit < 2:
            raise ValueError("measurement stopped")
        dest.mkdir()
        write(dest / "request.json", req)
        write(dest / "reserved.json", dict(prior=self.tokens, sent=fingerprint(req)))
        result = self.host.call(req, min(120, limit), None)
        write(dest / "reply.json", result)
        u = cli_study.usage(result)
        if (
            not u["response_id"]
            or u["response_id"] in self.ids
            or result.get("error")
            or result.get("exit") != 0
            or result.get("malformed_action")
        ):
            raise ValueError("invalid new reply")
        self.ids.add(u["response_id"])
        self.tokens += u["provider_prompt_tokens"] + u["provider_completion_tokens"]
        write(dest / "receipt.json", dict(usage=u, reply=fingerprint(result)))
        if self.tokens > g.TOTAL:
            raise ValueError("study overrun")
        return result


def rebuild(plan, task, meter, dest):
    base = g.source(Path(task["folder"]) / "workspace")
    holds = None
    ledger = []
    start = meter.tokens
    until = time.monotonic() + 240
    for i in range(2):
        d = dest / str(i)
        d.mkdir()
        req = candidate_request(task, base, holds)
        result = meter.call(req, d / "provider", until - time.monotonic())
        g.cost(result)
        if meter.tokens - start > g.CAP:
            raise ValueError("draft overrun")
        report = g.run_candidate(plan, task, base, [], json.loads(result["answer"]), d)
        if time.monotonic() > until:
            raise ValueError("late native result")
        ledger.append(report)
        if report["eligible"]:
            break
        holds = report["holds"]
    return dict(
        drafts=ledger,
        chosen=str(i) if report["eligible"] else None,
        calls=len(ledger),
        tokens=meter.tokens - start,
    )


def ordinary(plan, task, meter, dest):
    folder = Path(task["folder"]) / "workspace"
    base = g.source(folder)
    start = meter.tokens
    until = time.monotonic() + 240
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        tree = work / "project"
        shutil.copytree(folder, tree)
        calls = 0

        def ask(data, correction=False):
            nonlocal calls
            if calls >= 6:
                raise cli_study.DispatchRefused("six calls")
            files = g.source(tree)
            g.validate_public(task, files, base)
            req = dict(
                data,
                files=files,
                mode="codebox",
                repair_state=delivery.request_state(
                    files, task["editable"], base, calls, correction
                ),
            )
            result = meter.call(req, dest / f"provider-{calls}", until - time.monotonic())
            result["requested_state"] = req["repair_state"]
            delivery.audit_step(task, base, req, result, calls, correction)
            if result.get("repair_profile", "control") != cli_host.active_profile(req, "recheck"):
                raise ValueError("profile changed")
            if meter.tokens - start > g.CAP:
                raise ValueError("ordinary overrun")
            calls += 1
            if calls == 1 and result["empty_operations"]:
                return ask(data, True)
            return result

        question = (
            "Fix the C++ implementation in "
            + ", ".join(task["editable"])
            + ". "
            + task["prompt"]
            + "\nSave the changes on disk. Only change the listed files. Stay inside this task. Run sh check.sh and report the result."
        )
        try:
            handoff = cli_study.codebox(plan, work, question, ask, until, dest)
        except cli_study.DispatchRefused:
            return dict(calls=calls, tokens=meter.tokens - start, chosen=None, handoff="limit")
        files = g.source(tree)
        g.validate_public(task, files, base)
        shutil.copytree(tree, dest / "submission")
        return dict(
            calls=calls,
            tokens=meter.tokens - start,
            chosen="." if handoff == "answered" and files != base else None,
            handoff=handoff,
            snapshot=fingerprint(files),
        )


def bind(root, out, token):
    manifest = read(out / "manifest.json")
    plan, _, _ = g.inputs(root)
    if (
        token != fingerprint(manifest)
        or stamp() != manifest["versions"]
        or manifest["binary"] != plan["binary"]
    ):
        raise ValueError("invalid manifest")
    for t in manifest["tasks"]:
        if t["sha256"] != campaign.fingerprint(workers.files(Path(t["folder"]))):
            raise ValueError("task drift")
    return manifest, dict(plan, cli=manifest["cli"])


def collect(root, out, token):
    manifest, plan = bind(root, out, token)
    broker = cli_study.Broker()
    if broker.info != manifest["cli"]:
        raise ValueError("host mismatch")
    path = out / "work"
    path.mkdir()
    meter = Meter(broker)
    rows = []
    for j, t in enumerate(manifest["tasks"]):
        for method in [ordinary, rebuild] if j % 2 == 0 else [rebuild, ordinary]:
            dest = path / t["id"] / method.__name__
            dest.mkdir(parents=True)
            started = time.monotonic()
            row = method(plan, t, meter, dest)
            row.update(task=t["id"], method=method.__name__, seconds=time.monotonic() - started)
            write(dest / "decision.json", row)
            rows.append(row)
            cli_study.send(dict(progress=[t["id"], method.__name__, row["tokens"], row["chosen"]]))
    write(
        out / "sealed.json", dict(rows=rows, tokens=meter.tokens, calls=len(meter.ids), token=token)
    )


def score(root, out, token):
    m, plan = bind(root, out, token)
    sealed = read(out / "sealed.json")
    if sealed["token"] != token:
        raise ValueError("unlocked")
    tasks = {t["id"]: t for t in m["tasks"]}
    path = out / "score"
    path.mkdir()
    seen = set()
    balance = 0
    rows = []
    for r in sealed["rows"]:
        t = tasks[r["task"]]
        base = Path(t["folder"]) / "workspace"
        dest = out / "work" / r["task"] / r["method"]
        if read(dest / "decision.json") != r:
            raise ValueError("unsealed arm")
        prior = balance
        for i in range(r["calls"]):
            folder = (
                dest / f"provider-{i}" if r["method"] == "ordinary" else dest / str(i) / "provider"
            )
            u = read(folder / "receipt.json")
            raw = read(folder / "reply.json")
            req = read(folder / "request.json")
            if (
                read(folder / "reserved.json") != dict(prior=balance, sent=fingerprint(req))
                or fingerprint(raw) != u["reply"]
                or cli_study.usage(raw) != u["usage"]
                or u["usage"]["response_id"] in seen
            ):
                raise ValueError("unreconciled native calls")
            seen.add(u["usage"]["response_id"])
            balance += (
                u["usage"]["provider_prompt_tokens"] + u["usage"]["provider_completion_tokens"]
            )
        if balance - prior != r["tokens"]:
            raise ValueError("cost drift")
        grade = "no delivery"
        passed = False
        if r["chosen"] is not None:
            chosen = dest / r["chosen"]
            target = path / t["id"] / r["method"]
            target.mkdir(parents=True)
            snapshot = r["snapshot"] if r["method"] == "ordinary" else r["drafts"][-1]["snapshot"]
            if fingerprint(g.source(chosen / "submission")) != snapshot:
                raise ValueError("source drift")
            shutil.copyfile(chosen / "output.jsonl", target / "output.jsonl")
            grade, edits = controller.grade(
                plan, t, chosen / "submission", workers.files(base), target
            )
            row = dict(
                status=grade,
                edits=edits,
                handoff=controller.completion(target / "output.jsonl"),
                passed=grade == "pass",
            )
            passed = completion.assess(t["id"], row, target, plan["image"])["verified_delivery"]
        rows.append(dict(**r, grade=grade, verified=passed))
    if len(seen) != sealed["calls"] or balance != sealed["tokens"] or len(rows) != 2 * len(tasks):
        raise ValueError("incomplete report")
    result = dict(rows=rows, production=False, search=False, lock=token, usage=balance)
    write(out / "result.json", result)
    print([(x["task"], x["method"], x["verified"], x["tokens"]) for x in rows])


if __name__ == "__main__":
    op, root, out = sys.argv[1:4]
    args = (Path(root), Path(out))
    if op == "prepare":
        prepare(*args, json.load(sys.stdin))
    elif op == "collect":
        collect(*args, sys.argv[4])
    elif op == "score":
        score(*args, sys.argv[4])
    else:
        raise ValueError("unsupported")
