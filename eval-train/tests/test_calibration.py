"""Check discrimination independently of any model, including real compiler verdicts."""

import json
from pathlib import Path
import shutil
from types import SimpleNamespace

import pytest

from eval_suite import calibration, campaign, workers
import rrsi_loop

ROOT = Path(__file__).resolve().parents[1]


def test_ranker_rejects_false_savings_and_masked_losses():
    assert all(calibration.controls().values())


def panel(*, repeats=3, count=5, identical=False, lost=False):
    tasks = [
        dict(id=str(i), family=str(i), protected=False, split="evolve") for i in range(count + 1)
    ]
    tasks.append(dict(id="stable", family="stable", protected=True, split="retention"))
    plan = dict(
        arms={"baseline": {}, "probe": {}, "control": {}},
        tasks=tasks,
        repeats=repeats,
        objective="quality",
        alpha=0.05,
        token_cap=200,
    )
    rows = []
    for arm in plan["arms"]:
        for task in tasks:
            for i in range(repeats):
                passed = (
                    task["id"] in ("0", "stable")
                    or arm == "probe"
                    or (identical and arm == "control")
                )
                if lost and arm == "probe" and task["protected"] and i == 0:
                    passed = False
                rows.append(
                    dict(
                        arm=arm,
                        task=task["id"],
                        repeat=i,
                        tokens=100,
                        passed=passed,
                        status="pass" if passed else "fail",
                    )
                )
    return plan, dict(comparisons=campaign.report(plan, rows), unknown_spend=0)


def test_signal_requires_independent_gains_and_reliable_positives():
    reasons, signal = calibration.assess(*panel())
    assert not reasons and signal["sign_tail"] == 1 / 32
    for opts in ({"count": 1, "repeats": 50}, {"repeats": 1}, {"identical": True}, {"lost": True}):
        assert calibration.assess(*panel(**opts))[0]
    plan, report = panel()
    report["unknown_spend"] = 1
    assert calibration.assess(plan, report)[0]


def test_one_extra_solve_tied_with_one_control_loss_is_not_a_win():
    plan, report = panel()
    plan["objective"] = "local_accuracy"
    for arm in ("control", "probe"):
        tasks = report["comparisons"][arm]["baseline/evolve"]["tasks"]
        for name, pair in tasks.items():
            if name == "0":
                continue
            pair["baseline"].update(solved=2, pass_at_1=2 / 3)
            if arm == "control":
                pair["candidate"].update(solved=1, pass_at_1=1 / 3)
    reasons, signal = calibration.assess(plan, report)
    assert "insufficient independent gains above A/A variation" in reasons
    assert signal == dict(wins=0, non_tied_families=0, sign_tail=1.0)


def test_achievable_signal_depends_on_independent_families():
    for count, possible in [(4, False), (5, True)]:
        plan, report = panel(count=count)
        control = report["comparisons"]["control"]["baseline/evolve"]
        result = calibration.headroom(plan, control)
        assert result["attainable"] is possible
        assert result["best_sign_tail"] == 1 / 2**count
        control["tasks"]["1"]["candidate"]["solved"] = plan["repeats"]
        assert calibration.headroom(plan, control)["maximum_wins"] == count - 1


def test_local_gain_needs_more_than_spending_or_repetition():
    plan, report = panel()
    result = report["comparisons"]["probe"]["baseline/evolve"]
    result["tokens_delta"] = 200
    result["total_tokens_delta"] = 3600
    assert calibration.assess(plan, report)[0]
    plan["objective"] = "local_accuracy"
    assert not calibration.assess(plan, report)[0]
    result["losses"] = ["0"]
    assert calibration.assess(plan, report)[0]


def test_search_blocks_before_proposer_or_build(tmp_path, monkeypatch):
    plan = dict(image="worker", tasks=[dict(split="evolve"), dict(split="val")])
    monkeypatch.setattr(campaign, "plan_from", lambda _: plan)
    monkeypatch.setattr(workers, "solve", lambda *a: pytest.fail("started proposer"))
    args = SimpleNamespace(plan=tmp_path / "plan", rounds=1, calibration=None)
    with pytest.raises(ValueError, match="calibrate"):
        rrsi_loop.search(args, {})


def test_calibration_blinds_validation_and_rejects_aliases():
    baseline = dict(sha256="a")
    plan = dict(
        image="worker",
        tasks=[dict(split=s) for s in ("val", "evolve", "retention")],
        arms=dict(baseline=baseline, new=dict(sha256="b")),
        max_trials=30,
        repeats=3,
    )
    p = calibration.design(plan)
    assert p["arms"]["control"] == baseline and [t["split"] for t in p["tasks"]] == [
        "evolve",
        "retention",
    ]
    plan["arms"]["new"] = dict(baseline, binary="another-path")
    with pytest.raises(ValueError, match="differ"):
        calibration.design(plan)


@pytest.mark.parametrize(
    "name",
    [
        "clamp",
        "followup",
        "layers",
        "peak",
        "tickets",
        "ceiling",
        "overlap",
        "version",
        "sign",
        "linkage",
    ],
)
def test_compiler_separates_unchanged_reference_and_partial(tmp_path, name):
    folder = ROOT / "tasks" / "campaign" / ("cpp_" + name)
    task = campaign.load_tasks(ROOT, [dict(family=name, folder=str(folder))])[0]
    workers.qualify({}, task, tmp_path)
    tree = tmp_path / "tree"
    shutil.copytree(folder / "workspace", tree)
    before = workers.files(tree)
    assert workers.verify({}, task, tree, before, tmp_path / "noop")[0] == "missing_edit"
    shutil.copytree(folder / "solution", tree, dirs_exist_ok=True)
    assert workers.verify({}, task, tree, before, tmp_path / "good")[0] == "pass"
    if name == "followup":
        file = tree / "counter.h"
        file.write_text(file.read_text().replace("value += amount", "value = amount"))
        assert workers.verify({}, task, tree, before, tmp_path / "forgot")[0] == "fail"
    if name == "layers":
        shutil.copyfile(folder / "workspace" / "ui/panel.h", tree / "ui/panel.h")
        assert workers.verify({}, task, tree, before, tmp_path / "partial")[0] == "fail"


@pytest.mark.parametrize(
    "name,header",
    [
        ("clamp", "limit.h"),
        ("sign", "sign.h"),
        ("peak", "Source/peak.h"),
        ("ceiling", "blocks.h"),
        ("overlap", "slide.h"),
        ("version", "version.h"),
    ],
)
def test_header_requires_cross_unit_linkage(tmp_path, name, header):
    folder = ROOT / "tasks" / "campaign" / ("cpp_" + name)
    task = campaign.load_tasks(ROOT, [dict(family=name, folder=str(folder))])[0]
    tree = tmp_path / "tree"
    shutil.copytree(folder / "workspace", tree)
    shutil.copytree(folder / "solution", tree, dirs_exist_ok=True)
    file = tree / header
    code = file.read_text()
    assert "inline " in code
    file.write_text(code.replace("inline ", ""))
    assert workers.grade({}, task, tree, tmp_path / "broken.log") == "fail"


def test_peak_distinguishes_nonfinite_bug_from_alternative_fix(tmp_path):
    folder = ROOT / "tasks/campaign/cpp_peak"
    task = campaign.load_tasks(ROOT, [dict(family="peak", folder=str(folder))])[0]
    tree = tmp_path / "tree"
    shutil.copytree(folder / "workspace", tree)
    file = tree / "Source/peak.h"
    code = """#pragma once
#include <cmath>
inline double peak(const double* values, unsigned n) {
    double best = 0;
    while (n) {
        double value = std::fabs(values[--n]);
        if (value > best) best = value;
    }
    return best;
}
"""
    file.write_text(code)
    assert workers.grade({}, task, tree, tmp_path / "infinite.log") == "fail"
    file.write_text(code.replace("value > best", "std::isfinite(value) && value > best"))
    assert workers.grade({}, task, tree, tmp_path / "finite.log") == "pass"


def test_evidence_replayed_against_checks_and_meter(tmp_path, monkeypatch):
    tasks = campaign.load_tasks(
        ROOT, [dict(folder="tasks/campaign/cpp_" + s, family=s) for s in ("clamp", "tickets")]
    )
    plan = dict(
        tasks=tasks,
        image="local",
        arms=dict(baseline=dict(sha256="one"), new=dict(sha256="two")),
        max_trials=6,
        repeats=1,
        model="test",
        seed=11,
        objective="quality",
        alpha=0.05,
        token_cap=20,
    )
    # Only the solver and container transport are doubles. Exercise real snapshots, C++ and replay.
    grade = workers.grade
    monkeypatch.setattr(workers, "grade", lambda config, *args: grade({}, *args))

    def solve(config, arm, work, prompts, evidence):
        task = next(t for t in tasks if t["prompts"] == prompts)
        if task["protected"] or arm["sha256"] == "two":
            shutil.copytree(Path(task["folder"]) / "solution", work / "project", dirs_exist_ok=True)
        record = dict(
            status_code=200,
            model="test",
            usage_observed=True,
            provider_prompt_tokens=7,
            provider_completion_tokens=1,
        )
        (evidence / "usage.jsonl").write_text(json.dumps(record) + "\n")
        return dict(status="ok", tokens=8, calls=1)

    monkeypatch.setattr(workers, "solve", solve)
    result = calibration.calibrate(plan, tmp_path)
    assert not result["ready"] and result["retention_passes"] == 3
    assert calibration.calibrate(plan, tmp_path, replay=True) == result
    with pytest.raises(ValueError, match="blocked"):
        calibration.require_ready(plan, tmp_path)
    campaign.write(tmp_path / "readiness.json", dict(result, ready=True))
    with pytest.raises(ValueError, match="changed"):
        calibration.require_ready(plan, tmp_path)
    ledger = next(tmp_path.glob("trials/*/0/usage.jsonl"))
    ledger.write_text(
        ledger.read_text().replace('"provider_prompt_tokens": 7', '"provider_prompt_tokens": 8')
    )
    with pytest.raises(ValueError, match="metering"):
        calibration.require_ready(plan, tmp_path)


def test_dead_relay_does_not_lose_timeout(tmp_path, monkeypatch):
    from contextlib import nullcontext
    import sys

    record = SimpleNamespace(
        provider_prompt_tokens=4, provider_completion_tokens=9, usage_observed=True, status_code=200
    )
    meter = SimpleNamespace(base_url="local", blocked=None, snapshot_records=lambda: [record])
    monkeypatch.setattr(workers, "TokenAllocationProxy", lambda *a, **kw: nullcontext(meter))
    monkeypatch.setattr(
        workers, "_docker", lambda *a: [sys.executable, "-c", "import time; time.sleep(20)"]
    )
    stop = workers._stop
    monkeypatch.setattr(workers, "_stop", lambda proc, name: stop(proc, None))

    def dead(proc, *args):
        proc.wait(timeout=4)
        proc.stdin.write(b"pending")
        proc.stdin.flush()

    monkeypatch.setattr(workers, "_exchange", dead)
    work = tmp_path / "work"
    (work / "project").mkdir(parents=True)
    result = workers.solve(
        dict(model="test", timeout=0.2, endpoint="local", image="local", token_cap=100),
        campaign._arm(tmp_path, {"binary": sys.executable}),
        work,
        ["first", "next"],
        tmp_path,
    )
    assert (
        result["status"] == "timeout"
        and result["tokens"] is None
        and result["observed_tokens"] == 13
    )


def test_gepa_cannot_mutate_permissions_or_read_validation(tmp_path):
    from gepa_optimize import materialize

    plan = dict(arms={"baseline": {"binary": "/bin/sh"}})
    proposal = dict(
        turn_profile_toml='permission_mode="workspace_write"',
        inquiry_prompt="Read headers.",
        analyst_prompt="",
    )
    with pytest.raises(ValueError, match="only"):
        materialize(plan, proposal, tmp_path)
    proposal["turn_profile_toml"] = "source_first=true"
    spec = materialize(plan, proposal, tmp_path)
    arm = campaign._arm(tmp_path, spec)
    assert Path(arm["profile"]).read_text() == "max_turns = 24\nsource_first = true\n"
    Path(spec["inquiry_prompt"]).write_text("changed")
    assert campaign.arm_signature(campaign._arm(tmp_path, spec)) != campaign.arm_signature(arm)


def test_gepa_entry_requires_replay_even_before_import(tmp_path, monkeypatch):
    import sys
    import gepa_optimize

    monkeypatch.setattr(campaign, "plan_from", lambda _: {})
    monkeypatch.setattr(
        sys,
        "argv",
        [
            "gepa_optimize",
            "--plan",
            "sample",
            "--out",
            str(tmp_path / "out"),
            "--calibration",
            str(tmp_path / "absent"),
            "--reflection-model",
            "local",
        ],
    )

    def refuse(*args):
        raise ValueError("missing calibration")

    monkeypatch.setattr(calibration, "require_ready", refuse)
    with pytest.raises(ValueError, match="missing calibration"):
        gepa_optimize.main()
    assert not (tmp_path / "out").exists()


def local_plan(count):
    plan, _ = panel(count=count)
    plan.update(
        objective="local_accuracy",
        image="worker",
        arms=dict(baseline=dict(sha256="a"), new=dict(sha256="b")),
        token_cap=None,
        max_trials=1000,
    )
    return plan


def test_preflight_accounts_for_stable_task_families_and_alpha():
    plan = local_plan(4)
    check = calibration.preflight(calibration.design(plan))
    assert check["maximum_wins"] == 4 and check["best_sign_tail"] == 0.0625
    assert check["reasons"]
    plan = local_plan(5)
    dev = plan["tasks"]
    dev[0]["family"] = dev[1]["family"]
    check = calibration.preflight(calibration.design(plan))
    assert check["maximum_wins"] == 5 and not check["reasons"]
    assert check["attempts"] == 63
    plan["alpha"] = 0.01
    assert calibration.preflight(calibration.design(plan))["reasons"]
    plan["alpha"] = 0.2
    dev[2]["family"] = dev[1]["family"]
    assert calibration.preflight(calibration.design(plan))["reasons"]


def test_preflight_blocks_impossible_local_runs_without_spending(tmp_path, monkeypatch):
    monkeypatch.setattr(campaign, "execute", lambda *a, **k: pytest.fail("started trials"))
    for plan in (local_plan(3), dict(local_plan(5), repeats=2)):
        receipt = calibration.calibrate(plan, tmp_path / "never")
        assert not receipt["ready"] and receipt["preflight"]["reasons"]
        assert not (tmp_path / "never").exists()


def test_cli_preflight_never_issues_readiness(monkeypatch, capsys):
    import run_eval
    import sys

    monkeypatch.setattr(campaign, "execute", lambda *a, **k: pytest.fail("started trials"))
    for count, status in [(3, 2), (5, 0)]:
        monkeypatch.setattr(campaign, "plan_from", lambda path: local_plan(count))
        monkeypatch.setattr(sys, "argv", ["run_eval.py", "calibrate", "--plan", "p", "--preflight"])
        with pytest.raises(SystemExit) as result:
            run_eval.main()
        assert result.value.code == status
        output = json.loads(capsys.readouterr().out)
        assert "ready" not in output and output["maximum_wins"] == count


def test_local_proposal_targets_success_and_preserves_budgeted_prompt():
    goal = rrsi_loop.proposal_goal("local_accuracy")
    assert "verified C++ task success" in goal and "reducing total tokens" not in goal
    for objective in ("quality", "tokens"):
        assert "reducing total tokens" in rrsi_loop.proposal_goal(objective)
