"""Coding tasks stored as folders and scored by running their tests.

A task folder holds:

- ``task.json``: ``task_id``, ``category``, ``language``, ``split``, ``prompt``, ``test_command`` and
  optionally ``permission_mode`` (default ``workspace_write``), ``test_timeout_sec`` (default 120),
  ``expected_substrings``, ``expect_tool_use`` (default true) and ``forbidden_modified_paths``.
- ``workspace/``: the files the agent starts with.
- ``hidden/``: files copied over the workspace after the agent finishes and before the test runs,
  so the agent can neither read nor weaken the tests that score it.
- ``solution/``: files that, laid over ``workspace/``, solve the task. Used only by validation.

A task is valid when its starting workspace fails its test and the solution passes it.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess
from dataclasses import dataclass
from pathlib import Path
from typing import Any

REQUIRED_KEYS = ("task_id", "category", "language", "split", "prompt", "test_command")
TEST_OUTPUT_TAIL_CHARS = 1500


@dataclass
class TestOutcome:
    passed: bool
    detail: str


def read_task_dirs(root: Path, split: str) -> list[tuple[Path, dict[str, Any]]]:
    """Returns (task folder, task.json contents) for every task under ``root`` in ``split``
    (``all`` for every split), sorted by task id. A malformed task stops the load with its path."""
    if not root.is_dir():
        raise FileNotFoundError(f"task pack folder not found: {root}")
    found: list[tuple[Path, dict[str, Any]]] = []
    for meta_path in sorted(root.glob("*/task.json")):
        meta = json.loads(meta_path.read_text(encoding="utf-8"))
        missing = [k for k in REQUIRED_KEYS if not meta.get(k)]
        if missing:
            raise ValueError(f"{meta_path}: missing {missing}")
        if not (meta_path.parent / "workspace").is_dir():
            raise ValueError(f"{meta_path.parent}: no workspace/ folder")
        if split in ("all", meta["split"]):
            found.append((meta_path.parent, meta))
    found.sort(key=lambda item: item[1]["task_id"])
    return found


def prepare_workspace(task_dir: Path, dest: Path) -> Path:
    """Copies the task's starting files into ``dest`` and returns it."""
    shutil.copytree(task_dir / "workspace", dest, dirs_exist_ok=True)
    return dest


def run_hidden_tests(task_dir: Path, workspace: Path, test_command: str, timeout_sec: int) -> TestOutcome:
    """Lays ``hidden/`` over the workspace, runs the test command there and reports the result."""
    hidden = task_dir / "hidden"
    if hidden.is_dir():
        shutil.copytree(hidden, workspace, dirs_exist_ok=True)
    for cache in list(workspace.rglob("__pycache__")):
        shutil.rmtree(cache, ignore_errors=True)
    env = {**os.environ, "PYTHONDONTWRITEBYTECODE": "1"}
    try:
        proc = subprocess.run(
            test_command,
            shell=True,
            cwd=str(workspace),
            env=env,
            capture_output=True,
            text=True,
            check=False,
            timeout=timeout_sec,
        )
    except subprocess.TimeoutExpired:
        return TestOutcome(passed=False, detail=f"test command timed out after {timeout_sec}s")
    output = (proc.stdout + proc.stderr)[-TEST_OUTPUT_TAIL_CHARS:]
    return TestOutcome(passed=proc.returncode == 0, detail=f"exit {proc.returncode}: {output.strip()}")


def validate_task(task_dir: Path, meta: dict[str, Any], scratch: Path) -> dict[str, Any]:
    """Runs the task's test on the starting workspace (must fail) and on the solution (must pass)."""
    timeout_sec = int(meta.get("test_timeout_sec", 120))
    start = prepare_workspace(task_dir, scratch / "start")
    start_outcome = run_hidden_tests(task_dir, start, meta["test_command"], timeout_sec)
    solved = prepare_workspace(task_dir, scratch / "solved")
    solution = task_dir / "solution"
    if solution.is_dir():
        shutil.copytree(solution, solved, dirs_exist_ok=True)
    solved_outcome = run_hidden_tests(task_dir, solved, meta["test_command"], timeout_sec)
    has_expected_text = bool(meta.get("expected_substrings"))
    start_fails = (not start_outcome.passed) or has_expected_text
    return {
        "task_id": meta["task_id"],
        "valid": start_fails and solved_outcome.passed,
        "start_fails": start_fails,
        "solution_passes": solved_outcome.passed,
        "start_detail": start_outcome.detail,
        "solution_detail": solved_outcome.detail,
    }
