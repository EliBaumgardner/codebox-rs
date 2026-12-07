"""Tests that task folders load, run their hidden tests in the trial workspace and validate."""

from __future__ import annotations

import json
from pathlib import Path

from eval_suite.task_pack import prepare_workspace, read_task_dirs, run_hidden_tests, validate_task

TEST_FILE = """import unittest
from calc import add_one

class T(unittest.TestCase):
    def test_add_one(self):
        self.assertEqual(add_one(1), 2)

if __name__ == "__main__":
    unittest.main()
"""


def _make_task(root: Path, task_id: str = "py_add_one", split: str = "val") -> Path:
    task = root / task_id
    (task / "workspace").mkdir(parents=True)
    (task / "hidden").mkdir()
    (task / "solution").mkdir()
    (task / "workspace" / "calc.py").write_text("def add_one(x):\n    return x + 2\n", encoding="utf-8")
    (task / "hidden" / "test_calc.py").write_text(TEST_FILE, encoding="utf-8")
    (task / "solution" / "calc.py").write_text("def add_one(x):\n    return x + 1\n", encoding="utf-8")
    meta = {
        "task_id": task_id,
        "category": "bug_fix",
        "language": "python",
        "split": split,
        "prompt": "Fix add_one in calc.py.",
        "test_command": "python3 -m unittest -q test_calc",
    }
    (task / "task.json").write_text(json.dumps(meta), encoding="utf-8")
    return task


def test_read_task_dirs_filters_by_split_and_sorts(tmp_path: Path) -> None:
    _make_task(tmp_path, "b_task", "val")
    _make_task(tmp_path, "a_task", "val")
    _make_task(tmp_path, "c_task", "heldout")
    assert [m["task_id"] for _, m in read_task_dirs(tmp_path, "val")] == ["a_task", "b_task"]
    assert len(read_task_dirs(tmp_path, "all")) == 3


def test_read_task_dirs_names_a_task_missing_a_key(tmp_path: Path) -> None:
    task = _make_task(tmp_path)
    meta = json.loads((task / "task.json").read_text(encoding="utf-8"))
    del meta["test_command"]
    (task / "task.json").write_text(json.dumps(meta), encoding="utf-8")
    try:
        read_task_dirs(tmp_path, "val")
    except ValueError as exc:
        assert "test_command" in str(exc)
    else:
        raise AssertionError("accepted a task without test_command")


def test_hidden_tests_run_against_the_workspace(tmp_path: Path) -> None:
    task = _make_task(tmp_path / "tasks")
    ws = prepare_workspace(task, tmp_path / "ws")
    assert not (ws / "test_calc.py").exists()
    failing = run_hidden_tests(task, ws, "python3 -m unittest -q test_calc", 60)
    assert failing.passed is False
    assert failing.detail.startswith("exit 1")
    (ws / "calc.py").write_text("def add_one(x):\n    return x + 1\n", encoding="utf-8")
    assert run_hidden_tests(task, ws, "python3 -m unittest -q test_calc", 60).passed is True


def test_hidden_tests_replace_an_edited_test_file(tmp_path: Path) -> None:
    task = _make_task(tmp_path / "tasks")
    ws = prepare_workspace(task, tmp_path / "ws")
    (ws / "test_calc.py").write_text("import unittest\nunittest.main()\n", encoding="utf-8")
    assert run_hidden_tests(task, ws, "python3 -m unittest -q test_calc", 60).passed is False


def test_validate_task_requires_a_failing_start_and_a_passing_solution(tmp_path: Path) -> None:
    task = _make_task(tmp_path / "tasks")
    meta = json.loads((task / "task.json").read_text(encoding="utf-8"))
    result = validate_task(task, meta, tmp_path / "scratch")
    assert result["valid"] is True
    assert result["start_fails"] is True
    assert result["solution_passes"] is True
    (task / "solution" / "calc.py").write_text("def add_one(x):\n    return x + 3\n", encoding="utf-8")
    assert validate_task(task, meta, tmp_path / "scratch2")["valid"] is False


def _matrix_on_task(tmp_path: Path, arm_name: str, fixed: bool):
    import subprocess

    from eval_suite.token_efficiency import ArmExecutionOutput, ModelSpec, load_dataset_tasks, register_arm, run_token_matrix

    tasks_root = tmp_path / "tasks"
    _make_task(tasks_root)

    def _arm(ctx):
        if fixed:
            (ctx.workspace_dir / "calc.py").write_text("def add_one(x):\n    return x + 1\n", encoding="utf-8")
        subprocess.run(["python3", "-c", "import calc"], cwd=ctx.workspace_dir, check=False)
        return ArmExecutionOutput(returncode=0, response_text="", touched_files=[], wall_sec=0.01, trace_events=[])

    register_arm(arm_name, _arm)
    tasks = load_dataset_tasks(task_dir=tasks_root, split="val")
    model = ModelSpec(name="m", provider="openai", model_id="m", base_url=None)
    return tasks, run_token_matrix(arms=[arm_name], models=[model], tasks=tasks, repeats=1, use_proxy=False)[0]


def test_load_dataset_tasks_reads_a_task_pack_folder(tmp_path: Path) -> None:
    tasks, _ = _matrix_on_task(tmp_path, "task_pack_loader_arm", fixed=True)
    assert [t.task_id for t in tasks] == ["py_add_one"]
    spec = tasks[0]
    assert spec.permission_mode == "workspace_write"
    assert spec.expect_tool_use is True
    assert spec.language == "python"
    assert spec.test_command == "python3 -m unittest -q test_calc"
    assert spec.fixture_dir == str(tmp_path / "tasks" / "py_add_one")


def test_matrix_passes_a_trial_whose_edit_makes_the_hidden_tests_pass(tmp_path: Path) -> None:
    _, rec = _matrix_on_task(tmp_path, "task_pack_fixing_arm", fixed=True)
    assert rec.passed == 1
    assert rec.fail_reasons == []


def test_matrix_fails_a_trial_whose_workspace_still_fails_the_tests(tmp_path: Path) -> None:
    _, rec = _matrix_on_task(tmp_path, "task_pack_idle_arm", fixed=False)
    assert rec.passed == 0
    assert rec.fail_reasons == ["tests_failed"]
    assert rec.fail_detail.startswith("tests failed:")
