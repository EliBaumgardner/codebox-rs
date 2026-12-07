"""Tests that each trial records why it failed and that the scorecard separates outcomes from tool use."""

from __future__ import annotations

import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from eval_suite.token_efficiency import (
    ArmExecutionContext,
    ArmExecutionOutput,
    MatrixTrialRecord,
    ModelSpec,
    evaluate_matrix_trials,
    load_dataset_tasks,
    register_arm,
    run_bare_arm,
    run_token_matrix,
)

MOCK_MODEL = ModelSpec(name="mock-m", provider="openai", model_id="mock", base_url=None)


def _readme_task():
    return [t for t in load_dataset_tasks(suite="chat_triage", split="val") if t.task_id == "chat_readme_codename"]


def _agent_event(answer: str, observation: str) -> dict:
    return {
        "session_id": "s",
        "source": "agent",
        "message": answer,
        "tool_calls": [{"id": "c1", "name": "read_file", "arguments": {"path": "README.md"}}],
        "observations": [{"call_id": "c1", "content": observation}],
        "usage": {"prompt_tokens": 10, "completion_tokens": 5},
    }


def test_trial_record_names_the_failure_and_whether_the_evidence_was_reached() -> None:
    def _arm(ctx: ArmExecutionContext) -> ArmExecutionOutput:
        return ArmExecutionOutput(
            returncode=0,
            response_text="The codename is ORBIT-24",
            touched_files=[],
            wall_sec=0.01,
            trace_events=[_agent_event("The codename is ORBIT-24", "Codename: ORBIT-42")],
        )

    register_arm("scoring_wrong_answer_arm", _arm)
    rec = run_token_matrix(arms=["scoring_wrong_answer_arm"], models=[MOCK_MODEL], tasks=_readme_task(), repeats=1, use_proxy=False)[0]
    assert rec.passed == 0
    assert rec.fail_reasons == ["missing_expected_text"]
    assert rec.fail_detail == "missing ['ORBIT-42']"
    assert rec.evidence_reached is True
    assert rec.timed_out is False


def test_trial_record_marks_a_timeout_as_the_only_failure() -> None:
    def _arm(ctx: ArmExecutionContext) -> ArmExecutionOutput:
        return ArmExecutionOutput(
            returncode=124,
            response_text="",
            touched_files=[],
            wall_sec=1.0,
            trace_events=[],
            error="codebox-rig timed out after 1s",
        )

    register_arm("scoring_timeout_arm", _arm)
    rec = run_token_matrix(arms=["scoring_timeout_arm"], models=[MOCK_MODEL], tasks=_readme_task(), repeats=1, use_proxy=False)[0]
    assert rec.timed_out is True
    assert rec.fail_reasons == ["timeout"]
    assert rec.evidence_reached is False


def test_trial_record_leaves_evidence_unset_for_a_task_without_expected_text() -> None:
    def _arm(ctx: ArmExecutionContext) -> ArmExecutionOutput:
        return ArmExecutionOutput(returncode=0, response_text="hi", touched_files=[], wall_sec=0.01, trace_events=[])

    register_arm("scoring_chat_arm", _arm)
    hello = [t for t in load_dataset_tasks(suite="chat_triage", split="val") if t.task_id == "chat_hello"]
    rec = run_token_matrix(arms=["scoring_chat_arm"], models=[MOCK_MODEL], tasks=hello, repeats=1, use_proxy=False)[0]
    assert rec.passed == 1
    assert rec.fail_reasons == []
    assert rec.fail_detail == ""
    assert rec.evidence_reached is None


def _record(arm: str, task_id: str, rep: int, **kw) -> MatrixTrialRecord:
    base = dict(
        task_id=task_id,
        suite="chat_triage",
        split="val",
        category="c",
        model_name="m",
        model_id="m",
        arm=arm,
        repeat_idx=rep,
        passed=0,
        expect_tool_use=False,
        used_tools=False,
    )
    base.update(kw)
    return MatrixTrialRecord(**base)


def test_scorecard_separates_outcomes_failures_and_tool_use() -> None:
    trials = [
        _record("bare", "chat_hello", 0, passed=1),
        _record("bare", "chat_hello", 1, passed=1),
        _record("rig", "readme", 0, passed=1, expect_tool_use=True, used_tools=True, tool_calls=1, evidence_reached=True),
        _record(
            "rig", "readme", 1, expect_tool_use=True, timed_out=True, evidence_reached=False, fail_reasons=["timeout"]
        ),
    ]
    card = evaluate_matrix_trials(trials, split="val", repeats=2, suite="chat_triage")
    by_arm = {c["arm"]: c for c in card["cells"]}

    bare = by_arm["bare"]
    assert set(bare["primary_outcomes"]) == {"pass_at_1", "pass_at_1_stderr", "pass_pow_2"}
    assert bare["primary_outcomes"]["pass_at_1"] == 1.0
    assert bare["tool_use"]["tool_precision"] is None
    assert bare["tool_use"]["tool_recall"] is None
    assert bare["tool_use"]["tool_f1"] is None
    assert bare["tool_use"]["arg_validity_rate"] is None
    assert bare["tool_use"]["false_negative_tool_rate"] is None
    assert bare["failure_breakdown"]["timeout_rate"] == 0.0
    assert bare["failure_breakdown"]["evidence_reached_rate"] is None
    assert bare["failure_breakdown"]["fail_reason_counts"] == {}
    assert set(bare["guardrails"]) == {"orientation_lockout_rate", "unauthorized_side_effect_rate", "shell_bypass_count"}

    rig = by_arm["rig"]
    assert rig["primary_outcomes"]["pass_at_1"] == 0.5
    assert rig["tool_use"]["tool_precision"] == 1.0
    assert rig["tool_use"]["tool_recall"] == 0.5
    assert rig["tool_use"]["false_negative_tool_rate"] == 0.5
    assert rig["tool_use"]["arg_validity_rate"] == 1.0
    assert rig["failure_breakdown"]["timeout_rate"] == 0.5
    assert rig["failure_breakdown"]["evidence_reached_rate"] == 0.5
    assert rig["failure_breakdown"]["fail_reason_counts"] == {"timeout": 1}


class _SlowHandler(BaseHTTPRequestHandler):
    def do_POST(self) -> None:  # noqa: N802
        time.sleep(3)
        self.send_response(200)
        self.end_headers()

    def log_message(self, *args) -> None:
        return


def test_bare_arm_gives_up_at_the_model_request_timeout(tmp_path: Path) -> None:
    server = ThreadingHTTPServer(("127.0.0.1", 0), _SlowHandler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    try:
        model = ModelSpec(
            name="slow", provider="openai", model_id="m", base_url=f"http://127.0.0.1:{server.server_port}/v1", request_timeout_sec=1
        )
        ctx = ArmExecutionContext(task=_readme_task()[0], model=model, workspace_dir=tmp_path, trace_path=tmp_path / "t.jsonl")
        out = run_bare_arm(ctx)
    finally:
        server.shutdown()
    assert out.returncode == 1
    assert out.wall_sec < 2.5
    assert "timed out" in (out.error or "").lower()


def test_model_spec_timeouts_default_to_the_old_limits() -> None:
    spec = ModelSpec(name="m", provider="openai", model_id="m")
    assert spec.arm_timeout_sec == 240
    assert spec.request_timeout_sec == 180


if __name__ == "__main__":
    import inspect
    import tempfile

    for name, fn in sorted(globals().items()):
        if name.startswith("test_") and callable(fn):
            if inspect.signature(fn).parameters:
                fn(Path(tempfile.mkdtemp()))
            else:
                fn()
            print(f"ok {name}")
    print("ALL SCORING TESTS PASSED")
