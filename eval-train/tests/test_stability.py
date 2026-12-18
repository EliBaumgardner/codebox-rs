"""Scoped exploration must use real controller transitions and the verified endpoint."""

import pytest

from eval_suite import campaign
from luna import lifetime
from promotion.common import read
from rrsi import controller, control_paths, stability, transport, simulation
from test_luna_completion import saved
from test_rrsi import rows, tasks


def test_small_target_earns_one_descendant_without_changing_parent(tmp_path):
    runtime = control_paths.Scripted("concentrated", tmp_path).scoped()
    states, history = controller.evolve(runtime, 1 / 3, 0.05)
    first, next_edit, last = history["stability_recursive"]
    assert first["stability"]["target"] == [9, 9]
    assert not first["accepted"] and first["provisional"]
    assert first["paired"]["p_gain"] == 1 / 8
    assert next_edit["edit_base"] == first["candidate"]
    assert next_edit["parent"] == "H0" and last["edit_base"] == "H0"
    assert not states["stability_recursive"]["accepted"]
    assert history["paired_recursive"][1]["edit_base"] == "H0"
    assert history["stability_fixed"][1]["edit_base"] == "H0"
    assert not controller.conclude(runtime, states)["production"]


def test_inside_range_cost_evidence_and_historical_floor(tmp_path):
    runtime = control_paths.Scripted("clone", tmp_path).scoped()
    measure = runtime.measure

    def cheaper(label, bucket, panel, arms, seed):
        data = measure(label, bucket, panel, arms, seed)
        for row in data:
            if row["arm"] == "child":
                row["tokens"] = 90
                if label.endswith("common") and row["task"] == "common_20":
                    row.update(status="fail", passed=False)
        return data

    runtime.measure = cheaper
    states, logs = controller.evolve(runtime, 1 / 3, 0.02)
    assert logs["stability_recursive"][1]["edit_base"] == "stability_recursive_0"
    assert logs["stability_recursive"][0]["stability"]["other"] == [-1, 0]
    assert logs["stability_recursive"][2]["edit_base"] == "H0"
    assert all(s["parent"] == "H0" for s in states.values())
    assert not logs["paired_recursive"][0]["paired"]
    guard = tasks("anchor", 1, "retention")
    active = tasks("dev", 10)
    controls = dict.fromkeys(("parent", "baseline", "best", "child"), (2, 20))
    data = rows(active, controls) + rows(guard, dict.fromkeys(controls, (3, 20)))
    from rrsi import selection

    assert (
        "historical floor"
        in selection.screen(data, active + guard, 3, 0.9, 0.02, provisional=True)[
            "branch_holds"
        ]
    )


@pytest.mark.parametrize("mode", ["protected", "expensive", "clone", "harm"])
def test_no_unjustified_branch(tmp_path, mode):
    runtime = control_paths.Scripted(mode, tmp_path).scoped()
    if mode == "expensive":
        original = runtime.measure

        def excessive(label, bucket, panel, arms, seed):
            data = original(label, bucket, panel, arms, seed)
            for row in data:
                if row["arm"] == "child":
                    row["tokens"] = 150
            return data

        runtime.measure = excessive
    states, logs = controller.evolve(runtime, 1 / 3, 0.05)
    assert all(x["edit_base"] == "H0" for x in logs["stability_recursive"])
    assert states["stability_recursive"]["parent"] == "H0"


def test_more_verified_repairs_can_cover_higher_spend(tmp_path):
    runtime = control_paths.Scripted("expensive", tmp_path).scoped()
    states, logs = controller.evolve(runtime, 1 / 3, 0.05)
    first = logs["stability_recursive"][0]
    assert first["provisional"] and not first["accepted"]
    assert states["stability_recursive"]["parent"] == "H0"


def test_repeated_damage_and_unsupported_evidence():
    good = stability.Panel(2, 0, 12, 100, 100)
    lost = stability.Panel(2, -1, 12, 100, 100)
    assert not stability.review(lost, lost, 0.1, 0.1)["eligible"]
    assert stability.review(lost, good, 0.1, 0.1)["eligible"]
    assert not stability.review(good, stability.Panel(0, 2, 12, 100, 100), 0.1, 0.1)[
        "eligible"
    ]
    assert not stability.review(
        good, stability.Panel(2, 0, 12, 100, 90, delivery_loss=True), 0.1, 0.1
    )["eligible"]
    with pytest.raises(ValueError, match="price"):
        stability.review(good, stability.Panel(1, 0, 12, 0, 100), 0.1, 0.1)


def test_invalid_target_cannot_enter(tmp_path):
    runtime = control_paths.Scripted("clone", tmp_path).scoped()
    cfg = runtime.study["config"]
    for targets in [
        [],
        ["anchor_0"],
        ["common_0", "common_0"],
        ["common_0"],
        ["invalid"],
    ]:
        cfg["target_families"] = targets
        with pytest.raises(ValueError):
            stability.validate(runtime.study)


def test_campaign_replays_verified_delivery_without_overwriting_grade(
    tmp_path, monkeypatch
):
    folder = tmp_path / "task"
    folder.mkdir()
    task = dict(
        id="analysis_handoff",
        family="loader",
        folder=str(folder),
        sha256=campaign.fingerprint({}),
    )
    plan = dict(
        arms={"a": {}, "b": {}},
        seed=1,
        repeats=1,
        retries=0,
        tasks=[task],
        transport="rrsi-cli",
        scoring="verified-delivery-v1",
        max_trials=2,
        image="test",
    )
    monkeypatch.setattr(campaign.workers, "qualify", lambda *args: None)
    monkeypatch.setattr(transport, "audit", lambda *args: [])
    monkeypatch.setattr(lifetime, "audit", lambda *args: "pass")

    def trial(plan, task, arm, dest):
        return dict(saved(dest, held=arm is plan["arms"]["a"]), passed=True, tokens=12)

    monkeypatch.setattr(transport, "trial", trial)
    out = tmp_path / "out"
    observed = campaign._run(plan, out)
    assert observed == campaign._run(plan, out, replay=True)
    assert {r["arm"]: r["passed"] for r in observed} == {"a": False, "b": True}
    assert all(r["functional_grade"] == "pass" for r in observed)
    assert read(out / "trials/analysis_handoff.0.a/0/result.json")["passed"]
    monkeypatch.setattr(lifetime, "audit", lambda *args: "unresolved")
    with pytest.raises(ValueError, match="unresolved loader"):
        campaign._run(plan, out, replay=True)


def test_held_single_round_can_only_recommend_review():
    import round_one
    from test_round_one import observations

    data = observations()
    for row in data:
        row.update(passed=row["verified_delivery"], status="fail")
        if row["passed"]:
            row["status"] = "pass"
    panel = [
        dict(id=name, family=name, protected=False) for name in round_one.idea.TASKS
    ]
    plan = dict(tasks=panel, target_families=[panel[0]["family"]])
    result = round_one.summarize(data, plan)
    assert result["stability"]["investigate"]
    assert not result["advance"] and not result["production"]
    for row in data:
        if row["task"] == panel[0]["id"]:
            row["exposed"] = 0
    assert not round_one.summarize(data, plan)["stability"]["investigate"]


def test_prospective_panel_rejects_censoring_and_records_verified_prices():
    pool = []
    for i in range(45):
        for arm in ("A", "A2"):
            for k in range(3):
                pool.append(
                    dict(
                        task=i,
                        arm=arm,
                        repeat=k,
                        passed=k == 0,
                        tokens=100 + k,
                        incomplete=k == 2,
                        over_reference=False,
                    )
                )
    with pytest.raises(ValueError, match="exceed prospective"):
        simulation.Receipts(pool, 101)
    with pytest.raises(ValueError, match="prospective token cap"):
        simulation.Receipts(pool, None)
    archive = simulation.Receipts(pool, 102)
    from random import Random

    samples = simulation.draw(Random(1), archive, 6, 0, 0, "null", 1 / 3, Random(2))
    panel = simulation.scoped_panel(samples, 2)
    assert panel.child_tokens == 6 * 303 and panel.parent_tokens == panel.child_tokens
    assert not panel.delivery_loss and panel.target == panel.other == 0


def test_price_cannot_be_substituted_for_a_verified_native_study(tmp_path):
    from rrsi import qualification
    from promotion.common import write

    cfg = dict(useful=0.05, saving=0.10, noninferiority=0.02, policies=["paired"])
    study = dict(
        config=cfg,
        blocks=[["x", "y"]] * 3,
        lanes=["one", "two"],
        plan=dict(
            repeats=3,
            alpha=0.05,
            tasks=tasks("f", 3),
            model="same",
            revision="same",
            image="same",
            reasoning_effort="low",
            token_cap=5000,
            scoring="verified-delivery-v1",
        ),
    )
    design = dict(
        cfg,
        alpha=0.05,
        horizons=[3],
        fresh=2,
        common=3,
        protected=0,
        lanes=2,
        stage="development",
    )
    write(
        tmp_path / "protocol.json", dict(version=qualification.version(), design=design)
    )
    report = dict(
        design=design,
        replay=dict(protocol=study["plan"]),
        results={
            f"3/{name}": {
                p: dict(
                    completed=1,
                    bounds=dict(risk_upper=1, first=[0, 1]),
                    means=dict(accepted=0),
                )
                for p in simulation.selectors.POLICIES
            }
            for name in simulation.SCENARIOS
        },
    )
    write(tmp_path / "selector-report.json", report)
    write(tmp_path / "qualification.json", qualification.evaluate(report))
    with pytest.raises(ValueError, match="prospective cost"):
        qualification.verify(tmp_path, study)


def test_review_defers_relative_cost_only_within_the_combined_budget():
    first = stability.Panel(1, 0, 12, 100, 110)
    second = stability.Panel(1, 0, 12, 100, 90)
    assert stability.review(first, second, 0.05, 0.10)["eligible"]
    assert not stability.review(first, first, 0.05, 0.10)["eligible"]
