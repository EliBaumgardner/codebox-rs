"""Tests that one slow trial cannot end the token matrix and that trials reach disk as they finish."""

from __future__ import annotations

import stat
from pathlib import Path

from eval_suite.token_efficiency import (
    ArmExecutionContext,
    ArmExecutionOutput,
    ModelSpec,
    load_dataset_tasks,
    register_arm,
    run_codebox_rig_arm,
    run_token_matrix,
)


def test_codebox_rig_arm_timeout_returns_failed_output(tmp_path: Path) -> None:
    slow_bin = tmp_path / "slow-rig"
    slow_bin.write_text("#!/bin/sh\nsleep 5\n", encoding="utf-8")
    slow_bin.chmod(slow_bin.stat().st_mode | stat.S_IEXEC)
    task = load_dataset_tasks(suite="chat_triage", split="val")[0]
    ctx = ArmExecutionContext(
        task=task,
        model=ModelSpec(name="m", provider="openai", model_id="m", base_url=None, arm_timeout_sec=1),
        workspace_dir=tmp_path,
        trace_path=tmp_path / "trace.jsonl",
        codebox_bin=slow_bin,
    )
    out = run_codebox_rig_arm(ctx)
    assert out.returncode == 124
    assert out.response_text == ""
    assert out.error == "codebox-rig timed out after 1s"
    assert out.trace_events == []


def test_run_token_matrix_hands_each_trial_to_on_record() -> None:
    def _fake_arm(ctx: ArmExecutionContext) -> ArmExecutionOutput:
        return ArmExecutionOutput(
            returncode=0,
            response_text="ORBIT-42 Resource",
            touched_files=[],
            wall_sec=0.01,
            trace_events=[],
        )

    register_arm("resilience_mock_arm", _fake_arm)
    seen = []
    recs = run_token_matrix(
        arms=["resilience_mock_arm"],
        models=[ModelSpec(name="mock-m", provider="openai", model_id="mock", base_url=None)],
        tasks=load_dataset_tasks(suite="chat_triage", split="val"),
        repeats=2,
        use_proxy=False,
        on_record=seen.append,
    )
    assert len(recs) == 6
    assert seen == recs


if __name__ == "__main__":
    import tempfile

    with tempfile.TemporaryDirectory() as d:
        test_codebox_rig_arm_timeout_returns_failed_output(Path(d))
    test_run_token_matrix_hands_each_trial_to_on_record()
    print("ALL RESILIENCE TESTS PASSED")
