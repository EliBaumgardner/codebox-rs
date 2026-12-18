"""Incumbent measurement must not select a candidate or consume validation."""

from pathlib import Path
import json
import shutil
import sys

import pytest

from eval_suite import baseline, calibration, campaign, workers

ROOT = Path(__file__).resolve().parents[1]


def make_plan(tmp_path, monkeypatch):
    monkeypatch.setattr(campaign.subprocess, "check_output", lambda *args, **kwargs: "worker-id")
    config = campaign.read(ROOT / "calibration.example.json")
    config.update(
        arms={"baseline": {"binary": sys.executable}},
        repeats=3,
        max_trials=3,
        tasks=[dict(folder=str(ROOT / "tasks/campaign/cpp_version"), family="version")],
    )
    path = tmp_path / "input.json"
    campaign.write(path, config)
    return path, config


def test_baseline_rejects_validation_candidates_and_retries(tmp_path, monkeypatch):
    path, config = make_plan(tmp_path, monkeypatch)
    with pytest.raises(ValueError, match="candidate"):
        campaign.plan_from(path)
    for override in (
        dict(arms=dict(config["arms"], other={"binary": sys.executable})),
        dict(image=None),
        dict(retries=1),
    ):
        campaign.write(path, dict(config, **override))
        with pytest.raises(ValueError, match="isolated"):
            campaign.plan_from(path, baseline_only=True)
    config["tasks"][0]["folder"] = str(ROOT / "tasks/coding/cpp_header_mismatch")
    campaign.write(path, config)
    with pytest.raises(ValueError, match="exclude validation"):
        campaign.plan_from(path, baseline_only=True)


def test_planning_requires_two_isolated_builds_and_no_protected_data(tmp_path, monkeypatch):
    from plan_calibration import planning_panel

    path, config = make_plan(tmp_path, monkeypatch)
    config.pop("token_cap")
    config.pop("reasoning_effort", None)
    config.pop("max_output_tokens")
    config.update(objective="local_accuracy", model="coder", context_window=16384,
                  reply_reserve=4096, max_trials=6, endpoint="http://127.0.0.1:8080/v1")
    campaign.write(path, config)
    monkeypatch.delenv("CODEBOX_EVAL_DESKTOP", raising=False)
    with pytest.raises(ValueError, match="isolated desktop"):
        planning_panel(path)
    monkeypatch.setenv("CODEBOX_EVAL_DESKTOP", "1")
    with pytest.raises(ValueError, match="development cases"):
        planning_panel(path)
    config["tasks"] = [dict(folder=str(ROOT / "tasks/campaign/cpp_sign"), family="sign")]
    campaign.write(path, config)
    plan = planning_panel(path)
    assert plan["arms"]["control"] == plan["arms"]["baseline"]
    assert plan["token_cap"] is None
    assert plan["reasoning_effort"] == "xhigh"
    for effort in ("xhigh", "medium"):
        campaign.write(path, dict(config, reasoning_effort=effort))
        assert planning_panel(path)["reasoning_effort"] == effort
    for bad in (dict(token_cap=128000), dict(max_output_tokens=4096),
                dict(reply_reserve=16384), dict(max_trials=3), dict(retries=1)):
        campaign.write(path, dict(config, **bad))
        with pytest.raises(ValueError):
            planning_panel(path)


def test_planning_stops_on_invalid_and_preserves_reservation(tmp_path, monkeypatch):
    from plan_calibration import planning_panel

    path, config = make_plan(tmp_path, monkeypatch)
    monkeypatch.setenv("CODEBOX_EVAL_DESKTOP", "1")
    config.pop("token_cap")
    config.pop("max_output_tokens")
    config.update(objective="local_accuracy", model="coder", context_window=16384,
                  reply_reserve=4096, max_trials=6, endpoint="http://127.0.0.1:8080/v1",
                  tasks=[dict(folder=str(ROOT / "tasks/campaign/cpp_sign"), family="sign")])
    campaign.write(path, config)
    plan = planning_panel(path)
    monkeypatch.setattr(workers, "qualify", lambda *args: None)
    calls = iter(["fail", "timeout"])
    monkeypatch.setattr(workers, "trial", lambda *args: dict(status=next(calls), tokens=50))
    out = tmp_path / "out"
    out.mkdir()
    for _ in range(2):
        with pytest.raises(ValueError, match="unusable planning trial .*timeout"):
            campaign._run(plan, out)
    assert len(list(out.glob("trials/*/*/reserved.json"))) == 2


@pytest.mark.parametrize("local", [False, True])
def test_repeated_baseline_regrades_and_never_optimizes(tmp_path, monkeypatch, local):
    path, config = make_plan(tmp_path, monkeypatch)
    if local:
        monkeypatch.setenv("CODEBOX_EVAL_DESKTOP", "1")
        config.pop("token_cap")
        config.pop("max_output_tokens")
        config.update(objective="local_accuracy", model="coder", context_window=16384,
                      reply_reserve=4096, reasoning_effort="medium", endpoint="http://127.0.0.1:8080/v1")
        campaign.write(path, config)
    original_grade = workers.grade
    monkeypatch.setattr(workers, "grade", lambda plan, *args: original_grade({}, *args))

    def solve(plan, arm, work, prompts, evidence):
        fixture = Path(config["tasks"][0]["folder"])
        shutil.copytree(fixture / "solution", work / "project", dirs_exist_ok=True)
        record = dict(
            model=plan["model"],
            status_code=200,
            usage_observed=True,
            provider_prompt_tokens=40,
            provider_completion_tokens=10,
        )
        if local:
            record.update(original_prompt_tokens=18000, omitted_messages=2, counted_prompt_tokens=40,
                          requested_output_tokens=16384, reserved_output_tokens=16344, reasoning_effort="medium")
        (evidence / "usage.jsonl").write_text(json.dumps(record) + "\n")
        return dict(status="ok", tokens=50, calls=1)

    monkeypatch.setattr(workers, "solve", solve)
    monkeypatch.setattr(campaign, "select", lambda *a: pytest.fail("no candidate selection"))
    out = tmp_path / "out"
    result = baseline.measure(path, out)
    assert result["complete"] and result["all_repeats_passed"] == ["cpp_version"]
    assert result["attempts"] == result["verified_passes"] == 3
    assert result["tokens_per_success"] == 50 and result["observed_tokens"] == 150
    assert len(campaign.read(out / "positives.json")) == 3
    assert not (out / "readiness.json").exists()
    monkeypatch.setattr(workers, "solve", lambda *a: pytest.fail("no reroll"))
    assert baseline.measure(path, out) == result
    (out / "trials/cpp_version.0.baseline/0/submission/version.h").write_text("invalid")
    result = baseline.measure(path, out)
    assert not result["complete"] and not result["all_repeats_passed"]
    assert result["verified_passes"] == 2 and result["tokens_per_success"] is None
    assert len(campaign.read(out / "positives.json")) == 2


def test_missing_spend_and_duplicate_repeat(tmp_path, monkeypatch):
    path, _ = make_plan(tmp_path, monkeypatch)
    plan = campaign.plan_from(path, baseline_only=True)
    rows = [
        dict(arm="baseline", task="cpp_version", repeat=i, passed=True, status="pass", tokens=50)
        for i in range(3)
    ]
    rows[2].update(status="timeout", passed=False, tokens=None, observed_tokens=5)
    report = baseline.summarize(plan, rows, ["cpp_version.2.baseline"])
    assert not report["complete"] and report["verified_fraction"] == 2 / 3
    assert report["tokens_per_success"] is None and report["observed_tokens"] == 105
    with pytest.raises(ValueError, match="duplicate"):
        baseline.summarize(plan, rows[:-1] + [rows[0]], [])


def test_passing_first_checkpoint_cannot_replace_final_submission(tmp_path, monkeypatch):
    path, config = make_plan(tmp_path, monkeypatch)
    config["tasks"][0]["folder"] = str(ROOT / "tasks/campaign/cpp_followup")
    campaign.write(path, dict(config, repeats=1))
    plan = campaign.plan_from(path, baseline_only=True)
    key = "cpp_followup.0.baseline"
    trial = tmp_path / "trials" / key / "0"
    shutil.copytree(ROOT / "tasks/campaign/cpp_followup/solution", trial / "turn-1" / "submission")
    record = dict(
        model=plan["model"],
        status_code=200,
        usage_observed=True,
        provider_prompt_tokens=10,
        provider_completion_tokens=5,
    )
    (trial / "usage.jsonl").write_text(json.dumps(record) + "\n")
    row = dict(status="pass", passed=True, checks=["pass"], tokens=15, calls=1)
    campaign.write(trial / "result.json", row)
    grade = workers.grade
    monkeypatch.setattr(workers, "grade", lambda plan, *args: grade({}, *args))
    assert calibration.audit(plan, tmp_path) == ([], [key])
    campaign.write(trial / "result.json", dict(row, observed_tokens=5))
    with pytest.raises(ValueError, match="metering"):
        calibration.audit(plan, tmp_path)


def test_missing_is_neither_a_wrong_edit_nor_a_pass():
    from eval_suite.comparison import edit_counts

    def row(i, status, edits):
        return dict(arm="baseline", task="task", repeat=i, status=status, edits=edits)

    rows = [
        row(0, "pass", ["main.cpp"]),
        row(1, "fail", ["main.cpp"]),
        row(2, "missing_edit", []),
        row(3, "fail", []),  # frozen legacy evidence
        row(4, "pass", ["main.cpp"]),
    ]
    counts = edit_counts(rows, {"task.4.baseline"})
    assert counts == dict(
        passed_edits=1, failed_edits=1, missing_edits=2, invalid_attempts=1,
        submitted_edits=2, submitted_accuracy=0.5, submission_rate=0.4, success_per_attempt=0.2,
    )
    assert edit_counts(rows[2:4])["submitted_accuracy"] is None


def test_unchanged_submissions_survive_the_full_audit_and_keep_cost(tmp_path, monkeypatch):
    path, _ = make_plan(tmp_path, monkeypatch)
    grade = workers.grade
    monkeypatch.setattr(workers, "grade", lambda plan, *args: grade({}, *args))

    def no_change(plan, arm, work, prompts, evidence):
        usage = dict(model=plan["model"], status_code=200, usage_observed=True,
                     provider_prompt_tokens=40, provider_completion_tokens=10)
        (evidence / "usage.jsonl").write_text(json.dumps(usage) + "\n")
        return dict(status="ok", tokens=50, calls=1)

    monkeypatch.setattr(workers, "solve", no_change)
    result = baseline.measure(path, tmp_path / "out")
    assert result["complete"] and not result["invalid"]
    assert result["tasks"]["cpp_version"]["statuses"] == {"missing_edit": 3}
    assert result["submitted_accuracy"] is None and result["submission_rate"] == 0
    assert result["missing_edits"] == 3 and result["observed_tokens"] == 150
    assert result["passed_edits"] == result["failed_edits"] == 0
