"""Metered adapters for a predeclared development pilot."""

import json
import shutil
import tempfile
import time
from pathlib import Path
from eval_suite import campaign as c, workers
from eval_suite.token_proxy import (
    TokenAllocationProxy,
    _count_prompt,
    _desktop_metadata,
)
from luna import cli_host, cli_study, controller
from .context import shared_cli, shared_local, digest, version


def local_identity():
    props = _desktop_metadata(
        "/props", Path("/etc/codebox-model/evaluator.key").read_text().strip(), 10
    )
    if props["default_generation_settings"]["n_ctx"] != 16384:
        raise ValueError("context drift")
    return {k: props[k] for k in ("model_alias", "model_path", "build_info")}


def log_step(dest, stats):
    c.write(dest / f"step-{len(list(dest.glob('step-*.json')))}.json", stats)


def phase_counts(raw):
    """Count output phases without retaining provider text or tool arguments."""
    reasoning = visible = tools = 0
    stop = None
    for line in raw.splitlines():
        if line.startswith(b"data:"):
            line = line[5:].strip()
        if not line.startswith(b"{"):
            continue
        for choice in json.loads(line).get("choices", []):
            delta = choice.get("delta") or choice.get("message") or {}
            reasoning += len(delta.get("reasoning_content") or delta.get("reasoning") or "")
            visible += len(delta.get("content") or "")
            tools += len(delta.get("tool_calls") or [])
            stop = choice.get("finish_reason") or stop
    return dict(reasoning_chars=reasoning, visible_chars=visible, tool_chunks=tools, finish=stop)


class Meter(TokenAllocationProxy):
    started = None

    def _observe_reply(self, response):
        if self.started is not None:
            i = len(self.snapshot_records())
            c.write(self.dest / f"phase-{i}.json", dict(
                received=round(time.monotonic() - self.started, 4), **phase_counts(response)
            ))

    def _fit_history(self, body, count):
        delivery = {}
        if self.started is not None:
            delivery = dict(
                requested=round(time.monotonic() - self.started, 4),
                changes=workers.changed(self.names, workers.files(self.tree)),
                requested_reasoning=body.get("reasoning_budget_tokens"),
                forced_tools=sorted(t["function"]["name"] for t in body.get("tools", []))
                if body.get("tool_choice") == "required" else [],
            )
        count, omitted = super()._fit_history(body, count)
        before = body["messages"]
        sizes = {
            r: sum(len(json.dumps(m).encode()) for m in before if m["role"] == r)
            for r in {m["role"] for m in before}
        }
        saved = 0
        if self.variant == "shared":
            available = {}
            for name in self.names:
                path = self.tree / name
                if (
                    path.is_file()
                    and not path.is_symlink()
                    and path.stat().st_size < 1000000
                ):
                    try:
                        available[name] = path.read_text()
                    except (UnicodeError, OSError):
                        pass
            after = shared_local(before, available)
            if before != after:
                new = _count_prompt(
                    dict(body, messages=after), self._desktop_key, self.timeout_secs
                )
                if new < count:
                    saved = count - new
                    count = new
                    body["messages"] = after
        log_step(
            self.dest,
            dict(
                **delivery,
                bytes_by_role=sizes,
                saved_tokens=saved,
                omitted=omitted,
                variant=self.variant,
                before=c.fingerprint(before),
                after=c.fingerprint(body["messages"]),
            ),
        )
        return count, omitted


def local(plan, task, arm, dest):
    started = time.monotonic()
    config = dict(
        plan,
        objective="local_accuracy",
        model="coder",
        endpoint="http://127.0.0.1:8080/v1",
        token_cap=None,
        timeout=plan.get("local_solver_seconds", 600),
        shell_timeout=60,
        context_window=16384,
        reply_reserve=4096,
        reasoning_effort="xhigh",
        retries=0,
    )
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        tree = work / "project"
        shutil.copytree(Path(task["folder"]) / "workspace", tree)
        before = workers.files(tree)
        if plan.get("check_correction"):
            if "check.sh" not in task["forbidden_modified_paths"] or "check.sh" not in before:
                raise ValueError("missing protected public check")
            config["correction_files"] = list(task["editable"])
            config["public_support"] = sorted(
                f for f in task["forbidden_modified_paths"] if f in before
                and Path(f).name == f and (f == "check.sh" or Path(f).suffix in (".hpp", ".cpp"))
            )
        question = (
            "Fix the C++ implementation in "
            + ", ".join(task["editable"])
            + ". "
            + task["prompt"]
            + "\nSave the changes on disk. Only change the listed files. Stay inside this task. Run sh check.sh and report the result."
        )
        meter = Meter(
            config["endpoint"],
            expected_model="coder",
            context_window=16384,
            reply_reserve=4096,
            timeout_secs=config["timeout"],
            log_path=dest / "usage.jsonl",
            reasoning_effort="xhigh",
        )
        meter.tree, meter.names, meter.variant, meter.dest = tree, before, arm, dest
        if plan.get("delivery_metrics"):
            meter.started = started
        data = workers.solve(
            config, plan["binary"], work, [question], dest, controller_meter=meter
        )
        if meter.started is not None:
            data["solver_seconds"] = round(time.monotonic() - started, 4)
        handoff = controller.completion(dest / "output.jsonl")
        edits = []
        if data["status"] == "ok" and handoff != "unparseable":
            scored = plan.get("verified_local") and task["id"] != "probe"
            if scored:
                config["panel_test_seconds"] = config["shell_timeout"]
            data["status"], edits = controller.grade(config, task, tree, before, dest)
            if scored and data["status"] in ("pass", "fail", "missing_edit"):
                from .verification import assess

                data["delivery"] = assess(
                    task["id"], dict(status=data["status"], edits=edits, handoff=handoff),
                    dest, config["image"],
                )
                if (dest / "timeout.json").exists():
                    data["test_timeout"] = c.read(dest / "timeout.json")["stage"]
        return dict(
            data,
            passed=data["status"] == "pass",
            edits=edits,
            handoff=handoff,
            seconds=round(time.monotonic() - started, 3),
            reason=meter.blocked,
            revision="coder",
        )


class PilotBroker:
    def __init__(self, broker, variant, dest):
        self.broker = broker
        self.variant = variant
        self.dest = dest

    def call(self, req, left, check):
        if not req.get("repair_state") or req["mode"] != "codebox":
            raise ValueError("pilot requires state-aware worker")
        before, spec = cli_host.worker_prompt(req)
        payload = dict(req, pilot=self.variant)
        if self.variant == "shared":
            payload["prompt"] = shared_cli(req["prompt"], req["files"])
        after, newspec = cli_host.worker_prompt(payload)
        if newspec != spec or cli_host.catalog(payload["prompt"]) != cli_host.catalog(
            req["prompt"]
        ):
            raise ValueError("action contract changed")
        if self.variant == "control" and before != after:
            raise ValueError("control changed")
        result = self.broker.call(payload, left, check)
        matched = (
            result.get("protocol_sha256") == digest(after)
            and result.get("repair_state") == req["repair_state"]
            and result.get("catalog") == list(cli_host.catalog(req["prompt"]))
        )
        log_step(
            self.dest,
            dict(
                variant=self.variant,
                matched=matched,
                before=digest(before),
                after=digest(after),
                saved_bytes=len(before.encode()) - len(after.encode()),
                source_bytes=len(json.dumps(req["files"]).encode()),
                transcript_bytes=len(req["prompt"].encode()),
                schema_bytes=len(json.dumps(spec).encode()),
                wrapper_bytes=len(after.encode()),
                catalog_bytes=len(json.dumps(cli_host.catalog(req["prompt"])).encode()),
            ),
        )
        if not matched and not result.get("error"):
            result["error"] = "host protocol mismatch"
        return result


def luna(plan, task, arm, dest, broker, remaining):
    if broker.info.get("protocol") != version():
        raise ValueError("host drift")
    return cli_study.trial(
        dict(plan, delivery="state-aware"),
        task,
        "new",
        dest,
        min(240, remaining),
        PilotBroker(broker, arm, dest),
    )
