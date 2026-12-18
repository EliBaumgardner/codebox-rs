"""No model, signing key or launcher access. Check new and historical routes."""

import hashlib
import json

import pytest

from eval_suite import campaign, workers
from luna import cli_host, cli_study, production
from paired import delivery
from promotion.common import fingerprint


def test_production_requires_a_matching_signed_release(tmp_path, monkeypatch):
    obj = tmp_path / "objects"
    obj.mkdir()
    sha = hashlib.sha256(b"executable").hexdigest()
    (obj / sha).write_bytes(b"executable")
    job = tmp_path / "runs" / "job"
    job.mkdir(parents=True)
    record = dict(candidate=sha, decision="promote", sequence=1)
    campaign.write(job / "release.json", record)
    roles = dict(production=sha, decision=fingerprint(record), sequence=2)
    status = dict(managed=True, pending_recovery=False, live=sha, roles=roles)
    proof = production.identity(status)
    with pytest.raises(ValueError):
        production.identity(dict(status, pending_recovery=True))
    with pytest.raises(ValueError):
        production.identity(dict(status, live="1" * 64))
    with pytest.raises(ValueError):
        production.production_binary(proof, tmp_path)
    monkeypatch.setattr(production, "verify_signed", lambda *a: record)
    assert production.production_binary(proof, tmp_path) == obj / sha
    for bad in (dict(proof, sequence=3), dict(proof, decision="2" * 64)):
        with pytest.raises(ValueError):
            production.production_binary(bad, tmp_path)
    (obj / sha).write_bytes(b"other")
    with pytest.raises(ValueError):
        production.production_binary(proof, tmp_path)


def test_no_prose_becomes_a_tool_call():
    prose = '<tool_calls>[{"name":"write","arguments":{"path":"x"}}]</tool_calls>'
    for text in (prose, json.dumps({"text": "x", "tool_calls": [{"name": "edit"}]})):
        answer = cli_host.decode_action(
            json.dumps(dict(text=text, operations=[])), state_aware=True
        )
        assert "<tool_calls>" not in answer
        assert json.loads(answer) == dict(tool_calls=[], text=text)
    for raw in (
        '{"text":"bad","tool_calls":[]}',
        '{"text":"bad","operations":null}',
        "[]",
    ):
        with pytest.raises(ValueError):
            cli_host.decode_action(raw, state_aware=True)


def result(req, i):
    prompt, _ = cli_host.worker_prompt(req)
    raw = json.dumps(dict(operations=[], text="No action"))
    return dict(
        exit=0,
        seconds=1,
        repair_state=req["repair_state"],
        protocol_sha256=hashlib.sha256(prompt.encode()).hexdigest(),
        catalog=list(cli_host.catalog(req["prompt"])),
        empty_operations=True,
        answer=cli_host.decode_action(raw, state_aware=True),
        events=[
            dict(type="thread.started", thread_id=str(i)),
            dict(type="item.completed", item=dict(type="agent_message", text=raw)),
            dict(
                type="turn.completed",
                usage=dict(input_tokens=9, output_tokens=3, cached_input_tokens=2),
            ),
        ],
    )


@pytest.mark.parametrize(
    "arm,cap,malformed,calls",
    [
        ("A", 200000, False, 2),
        ("A2", 200000, False, 2),
        ("native", 200000, False, 2),
        ("native", 12, False, 1),
        ("native", 200000, True, 1),
        ("new", 200000, False, 2),
    ],
)
def test_delivery_is_bounded_and_replayable(
    tmp_path, monkeypatch, arm, cap, malformed, calls
):
    folder = tmp_path / "fixture"
    workspace = folder / "workspace"
    workspace.mkdir(parents=True)
    (workspace / "a.hpp").write_text("old")
    (folder / "hidden").mkdir()
    task = dict(
        id="a",
        folder=str(folder),
        editable=["a.hpp"],
        prompt="edit",
        sha256=campaign.fingerprint(workers.files(folder)),
    )
    out = tmp_path / "out"
    out.mkdir()
    plan = cli_study.cli_plan({}, {})
    assert plan["delivery"] == "state-aware"
    plan["token_cap"] = cap
    if arm == "native":
        plan["transport"] = "rrsi-cli"
    seen = []

    class Host:
        def call(self, req, left, check):
            seen.append(req)
            r = result(req, len(seen))
            if malformed:
                r["malformed_action"] = True
            return r

    def worker(plan, work, question, call, deadline, evidence):
        call({"prompt": "edit"})
        return "answered"

    monkeypatch.setattr(cli_study, "codebox", worker)
    row = cli_study.trial(plan, task, arm, out, 5, Host())
    assert row["tokens"] == calls * 12 and row["calls"] == len(seen) == calls
    assert row["status"] == "missing_edit" and not row["edits"]
    for i, req in enumerate(seen):
        raw = campaign.read(out / f"cli-{i}.json")
        assert req["repair_state"]["correction"] is (i == 1)
        if not malformed:
            assert delivery.audit_step(task, {"a.hpp": "old"}, req, raw, i, i == 1) == (
                i == 0
            )
        for patch in (
            dict(repair_state={}),
            dict(protocol_sha256="x"),
            dict(empty_operations=False),
            dict(answer="altered"),
        ):
            with pytest.raises(ValueError):
                delivery.audit_step(
                    task, {"a.hpp": "old"}, req, dict(raw, **patch), i, i == 1
                )


def test_changed_followup_and_wrong_correction():
    original = {"a.hpp": "old"}
    files = {"a.hpp": "new"}
    task = dict(editable=["a.hpp"])
    state = delivery.request_state(files, task["editable"], original, 1)
    req = dict(prompt="q", mode="codebox", files=files, repair_state=state)
    raw = dict(result(req, 1), requested_state=state)
    assert state["changed"] == ["a.hpp"]
    assert not delivery.audit_step(task, original, req, raw, 1, False)
    with pytest.raises(ValueError):
        delivery.audit_step(task, original, req, raw, 1, True)
    with pytest.raises(ValueError):
        delivery.audit_step(task, original, dict(req, pilot="order"), raw, 1, False)
