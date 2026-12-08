"""Tests that the matrix runs trials at once, keeps each trial's proxy records apart, and resumes a stopped run."""

from __future__ import annotations

import json
import sys
import threading
import time
from pathlib import Path

import run_eval
from eval_suite.token_efficiency import (
    ArmExecutionOutput,
    ModelSpec,
    load_dataset_tasks,
    register_arm,
    run_token_matrix,
    serialize_trials,
)


def _make_tasks(root: Path, count: int) -> list:
    for i in range(count):
        task = root / f"task_{i}"
        (task / "workspace").mkdir(parents=True)
        (task / "hidden").mkdir()
        (task / "solution").mkdir()
        (task / "workspace" / "note.txt").write_text("x\n", encoding="utf-8")
        meta = {
            "task_id": f"task_{i}",
            "category": "bug_fix",
            "language": "python",
            "split": "val",
            "prompt": "Do nothing.",
            "test_command": "true",
        }
        (task / "task.json").write_text(json.dumps(meta), encoding="utf-8")
    return load_dataset_tasks(task_dir=root, split="val")


def _output() -> ArmExecutionOutput:
    return ArmExecutionOutput(returncode=0, response_text="ok", touched_files=[], wall_sec=0.01, trace_events=[])


MODEL = ModelSpec(name="m", provider="openai", model_id="m", base_url=None)


def test_jobs_run_trials_at_once_and_return_each_trial_once(tmp_path: Path) -> None:
    def _slow_arm(ctx):
        time.sleep(0.5)
        return _output()

    register_arm("parallel_slow_arm", _slow_arm)
    tasks = _make_tasks(tmp_path / "tasks", 4)
    start = time.perf_counter()
    records = run_token_matrix(
        arms=["parallel_slow_arm"], models=[MODEL], tasks=tasks, repeats=2, use_proxy=False, jobs=8
    )
    elapsed = time.perf_counter() - start
    keys = sorted((r.task_id, r.repeat_idx) for r in records)
    assert keys == sorted((f"task_{i}", rep) for i in range(4) for rep in range(2))
    assert elapsed < 2.0


def test_jobs_default_to_one_trial_at_a_time(tmp_path: Path) -> None:
    active = {"now": 0, "most": 0}
    lock = threading.Lock()

    def _counting_arm(ctx):
        with lock:
            active["now"] += 1
            active["most"] = max(active["most"], active["now"])
        time.sleep(0.05)
        with lock:
            active["now"] -= 1
        return _output()

    register_arm("parallel_counting_arm", _counting_arm)
    tasks = _make_tasks(tmp_path / "tasks", 3)
    run_token_matrix(arms=["parallel_counting_arm"], models=[MODEL], tasks=tasks, repeats=2, use_proxy=False)
    assert active["most"] == 1


def test_trials_running_together_each_get_their_own_proxy(tmp_path: Path) -> None:
    barrier = threading.Barrier(2, timeout=10)
    proxies = []
    lock = threading.Lock()

    def _meeting_arm(ctx):
        barrier.wait()
        with lock:
            proxies.append(ctx.proxy)
        return _output()

    register_arm("parallel_meeting_arm", _meeting_arm)
    tasks = _make_tasks(tmp_path / "tasks", 2)
    model = ModelSpec(name="m", provider="openai", model_id="m", base_url="http://127.0.0.1:9/v1")
    run_token_matrix(
        arms=["parallel_meeting_arm"],
        models=[model],
        tasks=tasks,
        repeats=1,
        use_proxy=True,
        proxy_log_dir=tmp_path / "proxy_logs",
        jobs=2,
    )
    assert len(proxies) == 2
    assert proxies[0] is not None and proxies[1] is not None
    assert proxies[0] is not proxies[1]


def test_skip_leaves_out_trials_already_recorded(tmp_path: Path) -> None:
    called = []
    lock = threading.Lock()

    def _recording_arm(ctx):
        with lock:
            called.append(ctx.task.task_id)
        return _output()

    register_arm("parallel_recording_arm", _recording_arm)
    tasks = _make_tasks(tmp_path / "tasks", 2)
    records = run_token_matrix(
        arms=["parallel_recording_arm"],
        models=[MODEL],
        tasks=tasks,
        repeats=2,
        use_proxy=False,
        jobs=2,
        skip={("m", "parallel_recording_arm", 0, "task_0")},
    )
    keys = sorted((r.task_id, r.repeat_idx) for r in records)
    assert keys == [("task_0", 1), ("task_1", 0), ("task_1", 1)]
    assert len(called) == 3


class _Stop(Exception):
    pass


def test_resume_skips_recorded_trials_and_keeps_them_in_the_trials_file(tmp_path: Path) -> None:
    register_arm("parallel_resume_arm", lambda ctx: _output())
    tasks = _make_tasks(tmp_path / "tasks", 2)
    earlier = run_token_matrix(arms=["parallel_resume_arm"], models=[MODEL], tasks=tasks[:1], repeats=1, use_proxy=False)
    later = run_token_matrix(arms=["parallel_resume_arm"], models=[MODEL], tasks=tasks[1:], repeats=1, use_proxy=False)
    out = tmp_path / "card.json"
    out.with_suffix(".trials.json").write_text(json.dumps(serialize_trials(earlier)), encoding="utf-8")
    seen = {}

    def _fake_run_token_matrix(**kwargs):
        seen.update(kwargs)
        kwargs["on_record"](later[0])
        return later

    saved_fn, saved_argv = run_eval.run_token_matrix, sys.argv
    run_eval.run_token_matrix = _fake_run_token_matrix
    sys.argv = [
        "run_eval.py",
        "token-matrix",
        "--arms",
        "parallel_resume_arm",
        "--models",
        "qwen3-1.7b-local",
        "--repeats",
        "1",
        "--jobs",
        "3",
        "--resume",
        "--out",
        str(out),
    ]
    try:
        run_eval.main()
    finally:
        run_eval.run_token_matrix, sys.argv = saved_fn, saved_argv
    assert seen["jobs"] == 3
    assert seen["skip"] == {("m", "parallel_resume_arm", 0, "task_0")}
    saved = json.loads(out.with_suffix(".trials.json").read_text(encoding="utf-8"))
    assert sorted(t["task_id"] for t in saved) == ["task_0", "task_1"]


def test_without_resume_the_matrix_gets_no_skip_set(tmp_path: Path) -> None:
    seen = {}

    def _fake_run_token_matrix(**kwargs):
        seen.update(kwargs)
        raise _Stop

    saved_fn, saved_argv = run_eval.run_token_matrix, sys.argv
    run_eval.run_token_matrix = _fake_run_token_matrix
    sys.argv = ["run_eval.py", "token-matrix", "--models", "qwen3-1.7b-local", "--out", str(tmp_path / "card.json")]
    try:
        run_eval.main()
    except _Stop:
        pass
    finally:
        run_eval.run_token_matrix, sys.argv = saved_fn, saved_argv
    assert seen["jobs"] == 1
    assert seen["skip"] == set()


def test_a_trial_record_keeps_the_arms_response_outcome(tmp_path: Path) -> None:
    def _answering_arm(ctx):
        return ArmExecutionOutput(returncode=0, response_text="ok", touched_files=[], wall_sec=0.01, trace_events=[], response_outcome="needsYou")

    register_arm("outcome_arm", _answering_arm)
    tasks = _make_tasks(tmp_path / "tasks", 1)
    records = run_token_matrix(arms=["outcome_arm"], models=[MODEL], tasks=tasks, repeats=1, use_proxy=False)
    assert records[0].response_outcome == "needsYou"
