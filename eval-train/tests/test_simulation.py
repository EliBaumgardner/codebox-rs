from itertools import product
import json

import pytest

import simulate_evaluation as study


def test_randomization_cutoff_agrees_with_exhaustive_sign_swaps():
    for weights in ([1, 1, 1, 1], [1, 1, 1, 1, 1], [0, 1, 2, 3, 1, 2, 3], [0, 0]):
        outcomes = list(product(*[(w, -w) for w in weights]))
        totals = [sum(row) for row in outcomes]
        for row in outcomes:
            exact = sum(value >= sum(row) for value in totals) / len(totals)
            assert study.detects(row, 0.05) == (exact <= 0.05)


def test_current_rule_and_average_gain_disagree_on_one_lost_case():
    plan = study.panel(12, 3, 0.05)
    stable = (3, 3, 3)
    rows = [(0, 0, 3)] * 11 + [stable, stable]
    assert not study.screen(plan, rows)
    rows[0] = (3, 3, 2)
    assert study.detects([b - a for a, _, b in rows[:-1]], 0.05)
    assert "observed loss, violation or increased spend" in study.screen(plan, rows)


def test_invalid_episodes_and_lost_anchor_prevent_qualification():
    inputs = dict(families=8, repeats=3, worlds=10, seed=111, strata=[[1, 0, 1]])
    missing = study.simulate(**inputs, invalid=1)["rates"]
    assert missing["incomplete"]["rate"] == 1 and missing["paired"]["rate"] == 0
    lost = study.simulate(**inputs, retention=[1, 0])["rates"]
    assert lost["paired"]["rate"] == 1
    assert lost["paired_with_anchor"]["rate"] == lost["current_screen"]["rate"] == 0


def test_shared_draws_make_copies_identical_and_repeats_are_not_families():
    result = study.simulate(
        families=4, repeats=15, worlds=25, seed=2, strata=[[1, 0.25, 1]], shared=1
    )
    assert result["rates"]["paired_aa"]["count"] == 0
    assert result["rates"]["paired"]["count"] == 0
    assert "current_screen" not in result["rates"]
    assert result["preflight"]["attempts"] == 225


def test_replay_keeps_missing_and_refuses_changed_baselines():
    pairs = {
        "control": {"taskPairs": {"a": [[1, None], [0, 1]]}},
        "probe": {"taskPairs": {"a": [[1, 0], [0, 1]]}},
    }
    result = study.replay(pairs, 2)
    assert not result["complete"]
    assert result["control"]["matched"] == 1 and result["probe"]["matched_delta"] == 0
    pairs["probe"]["taskPairs"]["a"][0][0] = 0
    with pytest.raises(ValueError, match="baseline"):
        study.replay(pairs, 2)


def test_retired_tasks_stay_available_for_retention():
    plan = dict(tasks=[dict(id="cpp_say", split="retention"), dict(id="new", split="evolve")])
    assert not study.review(plan)["development_overlap"]
    plan["tasks"][0]["split"] = "evolve"
    assert study.review(plan)["development_overlap"] == ["cpp_say"]
    assert not study.review(plan)["all_retired"]


def test_design_shortlist_compares_same_experiment_and_can_be_empty(tmp_path):
    path = tmp_path / "input.json"
    rows = [
        dict(name=str(n), group="trial", parameters=dict(families=n, repeats=1, strata=[[1, 0, 1]]))
        for n in [12, 5, 4]
    ]
    spec = dict(
        scenarios=rows,
        worlds=100,
        seed=4,
        criteria=dict(minimum_detection=0.8, maximum_false_alarm=0.05),
    )
    path.write_text(json.dumps(spec))
    result = study.run(path)
    assert result["shortlist"]["trial"] == dict(name="5", attempts=18)
    assert result["planning_only"] and "ready" not in result
    assert study.compare_designs(result["simulations"][-1:], spec["criteria"]) == {"trial": None}
    rows[-1]["parameters"]["shared"] = 0.5
    path.write_text(json.dumps(spec))
    with pytest.raises(ValueError, match="within a group"):
        study.run(path)


def test_family_replay_keeps_related_tasks_together_and_withholds_incomplete_intervals():
    control = {"a": [[0, 0]], "b": [[0, 0]], "c": [[1, 1]]}
    probe = {"a": [[0, 1]], "b": [[0, 1]], "c": [[1, 0]]}
    summary = dict(control=dict(taskPairs=control), probe=dict(taskPairs=probe))
    plan = dict(
        repeats=1,
        seed=5,
        tasks=[dict(id=k, family=f, split="evolve") for k, f in zip("abc", "xxy")],
    )
    report = study.paired_replay(summary, plan)
    assert report["probe"]["family_delta"] == 0 and report["probe"]["matched_delta"] == 1 / 3
    assert report["probe"]["descriptive95"] == [-1, 1]
    summary["invalid"] = ["unverified"]
    assert "descriptive95" not in study.paired_replay(summary, plan)["probe"]
