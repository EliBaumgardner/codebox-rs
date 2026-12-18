"""A single frozen Luna CLI route for all study executables."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
from functools import lru_cache
from contextvars import ContextVar
from contextlib import contextmanager
import time

from eval_suite import campaign, workers
from luna import cli_study
from paired import delivery
from promotion.common import read, digest, fingerprint


_active = ContextVar("rrsi_limits", default=None)


@contextmanager
def allowance(calls, seconds):
    if calls < 1 or seconds <= 0:
        raise ValueError("exhausted inference budget")
    token = _active.set(dict(calls=calls, end=time.monotonic() + seconds))
    try:
        yield
    finally:
        _active.reset(token)


class Limited:
    def __init__(self, host):
        self.host = host

    def call(self, req, timeout, check):
        limits = _active.get()
        if limits is not None:
            timeout = min(timeout, limits["end"] - time.monotonic())
            if limits["calls"] <= 0 or timeout < 1:
                raise cli_study.DispatchRefused("exhausted inference budget")
            limits["calls"] -= 1
        return self.host.call(req, timeout, check)


def version():
    base = Path(__file__).resolve().parents[1]
    return fingerprint(
        {
            str(p.relative_to(base)): digest(p)
            for folder in (
                "rrsi",
                "rrsi/selectors",
                "paired",
                "luna",
                "promotion",
                "eval_suite",
            )
            for p in (base / folder).glob("*.py")
        }
        | {"sim": digest(base / "simulate_evaluation.py")}
    )


@lru_cache(maxsize=1)
def broker():
    return cli_study.Broker()


def connection(plan):
    host = broker()
    if host.info != plan["cli"] or plan["transport_digest"] != version():
        raise ValueError("changed CLI host or controller")
    return Limited(host)


def build_on_pc(request):
    # Operator selects the reviewed build command. No program or path from a model.
    cmd = json.loads(os.environ["CODEBOX_RRSI_BUILDER"])
    if not isinstance(cmd, list) or not cmd or not all(isinstance(a, str) for a in cmd):
        raise ValueError("missing operator build command")
    return json.loads(
        subprocess.check_output(
            cmd, input=json.dumps(request["build"]).encode(), timeout=5300
        )
    )


def trial(plan, task, arm, evidence):
    if (
        plan.get("delivery") != "state-aware"
        or len(task["prompts"]) != 1
        or not task.get("editable")
        or set(arm) != {"binary", "sha256"}
    ):
        raise ValueError("unsupported native panel")
    legacy = arm == plan["arms"].get("milestone") and plan.get(
        "legacy_milestone", False
    )
    config = dict(plan, binary=arm, legacy=legacy)
    row = cli_study.trial(
        config, task, "native", evidence, plan["timeout"], connection(plan)
    )
    if row["status"] in ("pass", "fail", "missing_edit"):
        output = read(evidence / "output.jsonl")
        row.update(
            read_savings=output.get("read_savings"),
            trace_digest=digest(evidence / "trace.jsonl"),
            submission_digest=fingerprint(workers.files(evidence / "submission")),
        )
    row.update(
        checks=[row["status"]], binary=arm["sha256"], deduplicate_reads=not legacy
    )
    if (
        row["tokens"] is None
        or row["tokens"] > plan["token_cap"]
        or row["status"] not in ("pass", "fail", "missing_edit")
    ):
        campaign.write(evidence / "hold.json", row)
        raise ValueError("unknown, over-budget or invalid CLI assignment")
    return row


def audit(plan, out, rows):
    if plan.get("delivery") != "state-aware" or plan["transport_digest"] != version():
        raise ValueError("transport drift")
    seen = set()
    tasks = {t["id"]: t for t in plan["tasks"]}
    for r in rows:
        arm = plan["arms"][r["arm"]]
        if (
            r.get("binary") != arm["sha256"]
            or r.get("deduplicate_reads")
            is not (
                not (r["arm"] == "milestone" and plan.get("legacy_milestone", False))
            )
            or digest(Path(arm["binary"])) != arm["sha256"]
        ):
            raise ValueError("unverified executable")
        key = campaign._key(r["arm"], r["task"], r["repeat"])
        path = out / "trials" / key / "0"
        calls = [json.loads(s) for s in (path / "usage.jsonl").read_text().splitlines()]
        if (
            not calls
            or len(calls) != r["calls"]
            or len(list(path.glob("cli-*.json"))) != len(calls)
            or len(list(path.glob("request-*.json"))) != len(calls)
        ):
            raise ValueError("missing CLI receipt")
        task = tasks[r["task"]]
        workspace = Path(task["folder"]) / "workspace"
        original = {n: (workspace / n).read_text() for n in workers.files(workspace)}
        correction = False
        first = read(path / "request-0.json")
        tokens = 0
        for i, entry in enumerate(calls):
            data = read(path / f"cli-{i}.json")
            req = read(path / f"request-{i}.json")
            if correction and req["prompt"] != first["prompt"]:
                raise ValueError("changed clarification request")
            correction = delivery.audit_step(task, original, req, data, i, correction)
            expected = cli_study.usage(data)
            rid = expected["response_id"]
            if (
                not rid
                or rid in seen
                or not expected.items() <= entry.items()
                or data.get("error")
                or data["exit"] != 0
                or entry["request_digest"] != campaign.fingerprint(req)
            ):
                raise ValueError("CLI receipt changed")
            seen.add(rid)
            tokens += (
                expected["provider_prompt_tokens"]
                + expected["provider_completion_tokens"]
            )
        if (
            (correction and tokens < plan["token_cap"])
            or not (0 < tokens <= plan["token_cap"])
            or tokens != r["tokens"]
            or tokens != r["observed_tokens"]
        ):
            raise ValueError("unsettled CLI spend")
        before = workers.files(workspace)
        after = workers.files(path / "submission")
        if (
            r.get("submission_digest") != fingerprint(after)
            or r.get("trace_digest") != digest(path / "trace.jsonl")
            or read(path / "output.jsonl").get("read_savings") != r.get("read_savings")
        ):
            raise ValueError("trace or submission changed")
        changes = workers.changed(before, after)
        if changes != r["edits"] or not set(changes) <= set(task["editable"]):
            raise ValueError("submission drift")
        if r["checks"] != [r["status"]] or r["passed"] != (r["status"] == "pass"):
            raise ValueError("verdict drift")
        with tempfile.TemporaryDirectory() as temp:
            grade, _ = workers.verify(
                plan, task, path / "submission", before, Path(temp)
            )
        if grade != r["status"]:
            raise ValueError("unstable independent grade")
    return sorted(seen)


def verified_rows(plan, out, rows):
    from luna import completion

    verified = []
    for row in rows:
        key = campaign._key(row["arm"], row["task"], row["repeat"])
        trial = out / "trials" / key / "0"
        evidence = completion.assess(row["task"], row, trial, plan["image"])
        verified.append(completion.scored(row, evidence))
    return verified
