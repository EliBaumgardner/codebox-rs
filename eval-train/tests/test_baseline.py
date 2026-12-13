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


def test_repeated_baseline_regrades_and_never_optimizes(tmp_path, monkeypatch):
    path, config = make_plan(tmp_path, monkeypatch)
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
