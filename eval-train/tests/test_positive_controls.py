import pytest

from rrsi import controller, control_paths, positive_controls
from rrsi.control_archive import delivery


@pytest.mark.parametrize("wins,expected", [(8, False), (9, True), (10, True)])
def test_primary_useful_boundary(tmp_path, wins, expected):
    runtime = control_paths.Scripted("distributed", tmp_path)
    runtime.study["config"].update(policies=["paired", "explore"], useful=0.05)
    candidate = runtime.prepare("explore_recursive", 0, "H0", [])["candidate"]
    original = runtime.counts

    def counts(name, bucket):
        base = original("H0", bucket)
        if name == candidate:
            return [1] * wins + base[wins:]
        return base

    runtime.counts = counts
    states = {
        lane: dict(accepted=[candidate] if lane == "explore_recursive" else [])
        for lane in (
            "paired_fixed",
            "paired_recursive",
            "explore_fixed",
            "explore_recursive",
        )
    }
    result = controller.conclude(runtime, states)
    primary = result["research"]["paired_recursive vs explore_recursive"]
    assert primary["nominate"] and primary["distinct"]
    assert result["primary_signal"] is expected
    assert primary["delta"] == wins / 180
    assert not result["adopt"] and not result["production"]


def test_decision_paths():
    results = control_paths.check()
    positive = results["distributed"]
    assert positive["claims"]["paired"] == dict(
        transfer=True, inheritance=True, replicated=False
    )
    assert positive["parents"]["paired_fixed"] == "H0"
    assert positive["parents"]["paired_recursive"] == "paired_recursive_2"
    rounds = positive["rounds"]["paired_recursive"]
    assert [r["accepted"] for r in rounds] == [True, False, True]
    assert rounds[2]["edit_base"] == rounds[0]["candidate"]
    concentrated = results["concentrated"]["rounds"]["paired_recursive"][0]
    assert concentrated["paired"]["delta"] == rounds[0]["paired"]["delta"]
    assert concentrated["paired"]["p_gain"] == 1 / 8
    assert not results["no_transfer"]["claims"]["paired"]["transfer"]
    assert not results["no_transfer"]["claims"]["paired"]["inheritance"]
    assert results["validation_loss"]["parents"] == positive["parents"]
    for key in (
        "clone",
        "harm",
        "protected",
        "expensive",
        "concentrated",
        "validation_loss",
    ):
        assert set(results[key]["finalists"].values()) == {"H0"}
        assert "research" not in results[key]["attempts"]
    for key, reason in (
        ("harm", "development decline"),
        ("protected", "protected loss"),
        ("expensive", "cost"),
    ):
        first = results[key]["rounds"]["paired_recursive"][0]
        assert reason + " against parent" in first["holds"]


def test_stopped_handoff_cannot_become_a_verified_pass(tmp_path):
    row = dict(
        handoff="budget_exhausted", edits=["file.cpp"], status="pass", tokens=200001
    )
    for log in ("verifier.log", "regrade.log"):
        (tmp_path / log).write_text("example completed\ncheck completed\n")
    (tmp_path / "output.jsonl").write_bytes(b"")
    assert not delivery(tmp_path, row, None)["verified_delivery"]
    with pytest.raises(ValueError):
        delivery(tmp_path, dict(row, tokens=199999), None)
    (tmp_path / "output.jsonl").write_text("unexpected")
    with pytest.raises(ValueError):
        delivery(tmp_path, row, None)


def test_matched_controls_and_unsupported_gains():
    caps = [3] * 10 + [0] * 35
    spread = positive_controls.clone(caps, 7, False)
    assert spread["6"]["signal"] == "gain"
    assert spread["12"]["signal"] == "inconclusive"
    assert positive_controls.clone(caps, 7, True)["6"]["signal"] == "inconclusive"
    assert positive_controls.clone(caps, 14, False) == {"infeasible": True}
    pool = [[(1, 2, 0), (1, 2, 0)]] * 45
    draws = positive_controls.simulate(pool, 1, 10)
    assert draws["7/6"]["infeasible"]["count"] == 10
    assert draws["0/6"]["gain"]["count"] == 0


def test_plan_resolution_is_best_case_only():
    summary = positive_controls.resolution([6, 12, 60, 200], 3, 0.05, 12)
    assert summary["minimum_winning_families"] == 8
    assert [b["minimum_extra_passes"] for b in summary["blocks"]] == [None, 8, 8, 12]
    assert summary["best_case_only"]


def test_witnesses_are_task_specific_and_missing_slots_block():
    names = [str(i) for i in range(45)]
    audit = dict(
        tasks=[dict(id=n, family=n, protected=False) for n in names],
        copies=dict(
            rows=[
                dict(
                    task=n,
                    repeat=i,
                    arm=arm,
                    passed=False,
                    status="fail",
                    tokens=1,
                    over_reference=False,
                )
                for n in names
                for arm in ("A", "A2")
                for i in range(3)
            ]
        ),
        adapter=dict(rows=[dict(task="0", passed=True)]),
    )
    groups = positive_controls.families(audit)
    assert groups[0][1][2] == 3
    assert sum(pair[1][2] for pair in groups) == 3
    audit["copies"]["rows"].pop()
    with pytest.raises(ValueError, match="incomplete matched block"):
        positive_controls.families(audit)


def test_diagnostic_refuses_existing_output(tmp_path):
    path = tmp_path / "result"
    path.write_text("original")
    with pytest.raises(ValueError, match="fresh diagnostic"):
        positive_controls.run(None, None, path)
    assert path.read_text() == "original"


def test_adapter_keeps_the_planned_second_look():
    tasks = [dict(id=str(i), family=str(i), area="cpp") for i in range(6)]
    rows = []
    for task in tasks:
        for arm in ("old", "new"):
            for repeat in range(3):
                status = "pass" if arm == "new" else "fail"
                rows.append(dict(
                    task=task["id"], arm=arm, repeat=repeat, tokens=1,
                    passed=status == "pass", status=status, functional=status,
                ))
    audit = dict(
        tasks=tasks, adapter=dict(rows=rows),
        schedule=dict(looks=[[3, 0.01], [6, 0.04]], proposals=1, seed=1),
    )
    result = positive_controls.adapter(audit)
    assert result["verified"]["signal"] == "continue"
    assert not result["verified"]["nominate"]
