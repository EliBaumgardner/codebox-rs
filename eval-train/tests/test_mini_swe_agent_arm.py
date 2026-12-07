"""Tests that the mini-swe-agent arm runs `mini` in the task workspace and reads its trajectory."""

from __future__ import annotations

import json
import os
from pathlib import Path

from eval_suite.token_efficiency import (
    ARM_REGISTRY,
    ArmExecutionContext,
    EvalTaskSpec,
    ModelSpec,
    run_mini_swe_agent_arm,
)

TRAJECTORY = {
    "info": {"exit_status": "Submitted", "submission": ""},
    "messages": [
        {"role": "system", "content": "sys"},
        {"role": "user", "content": "task"},
        {
            "role": "assistant",
            "content": "Reading the file.",
            "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "bash", "arguments": "{\"command\": \"cat calc.py\"}"}}],
        },
        {"role": "tool", "tool_call_id": "c1", "content": "{\"returncode\": 0, \"output\": \"ORBIT-42\"}"},
        {"role": "assistant", "content": "The code is ORBIT-42.", "tool_calls": []},
    ],
}

FAKE_MINI = """#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
out = args[args.index("-o") + 1]
json.dump({"cwd": os.getcwd(), "args": args, "configured": os.environ.get("MSWEA_CONFIGURED")}, open(os.environ["FAKE_MINI_LOG"], "w"))
open(out, "w").write(os.environ["FAKE_MINI_TRAJ"])
"""


def _ctx(tmp_path: Path) -> ArmExecutionContext:
    ws = tmp_path / "ws"
    ws.mkdir()
    task = EvalTaskSpec(task_id="t1", suite="s", split="val", category="c", prompt="Find the code.")
    model = ModelSpec(name="m", provider="openai", model_id="qwen3:4b", base_url="http://localhost:11434/v1")
    return ArmExecutionContext(task=task, model=model, workspace_dir=ws, trace_path=tmp_path / "trace.jsonl")


def test_mini_arm_is_registered() -> None:
    assert ARM_REGISTRY["mini-swe-agent"] is run_mini_swe_agent_arm


def test_mini_arm_runs_in_the_workspace_and_parses_the_trajectory(tmp_path: Path, monkeypatch) -> None:
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    (bin_dir / "mini").write_text(FAKE_MINI, encoding="utf-8")
    (bin_dir / "mini").chmod(0o755)
    log = tmp_path / "log.json"
    monkeypatch.setenv("PATH", f"{bin_dir}{os.pathsep}{os.environ['PATH']}")
    monkeypatch.setenv("FAKE_MINI_LOG", str(log))
    monkeypatch.setenv("FAKE_MINI_TRAJ", json.dumps(TRAJECTORY))
    ctx = _ctx(tmp_path)

    out = run_mini_swe_agent_arm(ctx)

    called = json.loads(log.read_text(encoding="utf-8"))
    assert Path(called["cwd"]).resolve() == ctx.workspace_dir.resolve()
    args = called["args"]
    assert args[args.index("-m") + 1] == "openai/qwen3:4b"
    assert args[args.index("-t") + 1] == "Find the code."
    assert "-y" in args and "--exit-immediately" in args
    assert f"environment.cwd={ctx.workspace_dir}" in args
    assert "model.model_kwargs.api_base=http://localhost:11434/v1" in args
    assert "model.cost_tracking=ignore_errors" in args
    assert called["configured"] == "true"
    assert out.returncode == 0
    assert "ORBIT-42" in out.response_text
    agent = [e for e in out.trace_events if e["source"] == "agent"][0]
    assert agent["tool_calls"] == [{"id": "c1", "name": "bash", "arguments": {"command": "cat calc.py"}}]
    assert agent["observations"] == [{"call_id": "c1", "content": "{\"returncode\": 0, \"output\": \"ORBIT-42\"}"}]


def test_mini_arm_reports_a_missing_binary(tmp_path: Path, monkeypatch) -> None:
    monkeypatch.setenv("PATH", str(tmp_path / "empty"))
    out = run_mini_swe_agent_arm(_ctx(tmp_path))
    assert out.returncode == 127
    assert "mini" in (out.error or "")
