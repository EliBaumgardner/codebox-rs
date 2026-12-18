"""Budget handoffs, reporting, and isolated gate-instruction tests. No provider."""

import json

import pytest

from checkpoint import Checkpoint, Script, boundary
from checkpoint_screen import accepted, summarize
from gate_notice import NOTICE, findings, variant
from luna import cli_host, cli_study
from promotion.common import read


def test_boundary_is_a_prefix_not_an_overrun_waiver():
    assert boundary([112670, 87330], 87330) == 2
    assert boundary([112671, 1], 87330) == 1
    assert boundary([112671, 90000], 87330) == 1
    assert boundary([1000] * 7, 87330) == 6
    assert boundary([100000, 110000], 87330) == 2
    assert boundary([200001], 87330) == 1
    for v in (-1, 0, True, 200001):
        with pytest.raises(ValueError):
            Checkpoint(v, None)


def test_stop_does_not_mutate_or_invent_usage(tmp_path):
    tree = tmp_path / "tree"
    tree.mkdir()
    src = tree / "x.hpp"
    src.write_text("value")
    guard = Checkpoint(100000, tmp_path)
    stop = guard.finish(tree, {"prompt": "public request"})
    assert list(stop) == ["answer"] and json.loads(stop["answer"])["tool_calls"] == []
    guard.verify(tree, "held")
    receipt = read(tmp_path / "checkpoint.json")
    assert receipt["native"] == "held" and len(receipt["requests"]) == 1
    assert not (tmp_path / "usage.jsonl").exists()
    src.write_text("changed")
    with pytest.raises(ValueError, match="mutated"):
        guard.verify(tree, "answered")


def test_gate_retry_is_bounded(tmp_path):
    tree = tmp_path / "project"
    tree.mkdir()
    guard = Checkpoint(87330, tmp_path)
    for _ in range(6):
        guard.finish(tree, {})
    with pytest.raises(ValueError, match="did not finish"):
        guard.finish(tree, {})


def test_handoff_distinguishes_functional_pass_and_answer():
    source = dict(
        status="pass", tokens=170000, calls=3, handoff="answered", edits=["a"]
    )
    for outcome in ("checkpoint_held", "checkpoint_answered"):
        changed = dict(
            source, tokens=127000, calls=2, handoff=outcome, same_files=True, drift=1
        )
        assert not accepted(changed)
        counts = summarize({"a": source}, {"a": changed})["totals"]
        assert counts["lost_pass"] == 0 and counts["passes"] == 1
        assert counts["lost_answered_pass"] == 1 and counts["answered_pass"] == 0
        assert counts["new_hold"] == int(outcome == "checkpoint_held")


def test_replay_refuses_wrong_envelope_and_out_of_budget_call(tmp_path):
    (tmp_path / "usage.jsonl").write_text(json.dumps(dict(request_digest="previous")))
    text = json.dumps(dict(text="No operation <tool_calls>", operations=[]))
    state = {"phase": "initial"}
    data = dict(
        events=[
            {"type": "item.completed", "item": {"text": text, "type": "agent_message"}}
        ],
        answer=cli_host.decode_action(text),
        empty_operations=True,
        requested_state=state,
        repair_state=state,
    )
    path = tmp_path / "cli-0.json"
    path.write_text(json.dumps(data))
    script = Script(tmp_path, 1)
    req = dict(repair_state=state, prompt="")
    assert script.call(req, 1, None)["answer"] == cli_host.decode_action(
        text, state_aware=True
    )
    with pytest.raises(ValueError, match="unexpected dispatch"):
        script.call(req, 1, None)
    path.write_text(json.dumps(dict(data, answer="different")))
    with pytest.raises(ValueError, match="drift"):
        Script(tmp_path, 1).call(req, 1, None)


def test_trial_cannot_use_checkpoint_in_ordinary_plan(tmp_path, monkeypatch):
    tree = tmp_path / "workspace"
    tree.mkdir()
    (tree / "x").write_text("initial")
    dest = tmp_path / "out"
    dest.mkdir()
    task = dict(
        folder=str(tmp_path),
        editable=["x"],
        prompt="work",
        sha256=cli_study.campaign.fingerprint(cli_study.workers.files(tmp_path)),
    )
    monkeypatch.setattr(cli_study, "codebox", lambda plan, work, q, call, *a: call({}))
    r = cli_study.trial(
        dict(delivery="state-aware"),
        task,
        "A",
        dest,
        60,
        None,
        checkpoint=Checkpoint(87330, dest),
    )
    assert (
        r["reason"] == "checkpoint outside isolated replay" and r["status"] == "invalid"
    )


def test_notice_and_first_edit_findings():
    source = cli_study.Path(cli_host.__file__).parents[1] / "paired/delivery.py"
    amended = variant(source.read_text())
    assert amended.count(NOTICE) == 1
    with pytest.raises(ValueError):
        variant(amended)
    with pytest.raises(ValueError):
        variant("different implementation")
    item = dict(
        tool_calls=[{"name": "edit_file"}],
        observations=[
            {"content": "[VIOLATION] Never use ternary operators: test.cpp:9"}
        ],
    )
    assert findings([item]) == ["Never use ternary operators"]
    assert findings([dict(item, observations=[]), item]) == []
    assert findings([]) is None


def test_failed_delivery_receipt_followed_by_driver_message():
    from drive_gate_notice import parse_result

    result = dict(grade="fail", plan="1234")
    lines = ["Frozen production check 1234", json.dumps(result), "repair did not pass"]
    assert parse_result(lines, 1) == result
    with pytest.raises(ValueError):
        parse_result(lines, 0)
    with pytest.raises(ValueError):
        parse_result(lines[:1] + ["unrelated diagnostic"], 1)
    with pytest.raises(ValueError):
        parse_result(["Frozen production check other", *lines[1:]], 1)


def test_pilot_summary_charges_failures_and_keeps_unknown_yield():
    from gate_notice_report import summary

    r = dict(
        grade="fail",
        calls=4,
        tokens=50,
        edits=["x"],
        handoff="held",
        seconds=3,
        cached=20,
        findings=["x"],
    )
    assert summary([])["per_pass"] is None
    assert summary([r])["per_pass"] is None
    combined = summary([r, dict(r, grade="pass", handoff="answered")])
    assert combined["per_pass"] == 100
    assert combined["calls"] == 8 and combined["held"] == 1


def test_review_does_not_trade_lost_pass_for_another_win():
    from gate_notice_report import review_pairs

    good = dict(grade="pass", handoff="answered", edits=["x"])
    held = dict(good, grade="fail", handoff="held")
    wrong = dict(held, handoff="answered")
    lost = dict(held, grade="missing_edit", edits=[])
    flags = review_pairs(
        dict(
            one=dict(current=good, notice=lost),
            two=dict(current=held, notice=good),
            three=dict(current=held, notice=wrong),
            four=dict(current=wrong, notice=wrong),
            five={},
        )
    )
    assert flags == dict(
        one=["lost_pass", "lost_answer", "lost_edit"],
        three=["new_answer_without_pass"],
        five=["incomplete"],
    )
