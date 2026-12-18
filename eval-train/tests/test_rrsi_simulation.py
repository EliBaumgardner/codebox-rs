import pytest
from rrsi import simulation as sim, qualification
from test_rrsi import selection, rows, tasks


def test_resampling_and_trajectory_vetoes():
    design = dict(alpha=0.05, common=11, protected=1, fresh=12, lanes=4, tolerance=0.1)
    pool = [((1, 0, 1), (0, 1, 1)), ((0, 0, 1), (1, 0, 1))]
    results = sim.compare(pool, design, "target", 3, range(12))
    assert results == sim.compare(pool, design, "target", 3, range(12))
    for name in ("protected", "expensive"):
        for policy, r in sim.trial(pool, design, name, 3, 17).items():
            assert r["common_vetoes"] == 6 and r["assignments"] == 864
            assert r["zero"] and not r["accepted"] and not r["looks"]
    assert sim.interval(0, 10000)[1] < 0.05
    assert sim.interval(0.8, 10000)[0] < 0.8


def test_qualification_requires_final_bounds_and_includes_full_horizon():
    d = dict(stage="final", horizons=list(sim.HORIZONS), useful=0.05)
    data = {
        f"{h}/{s}": {
            p: dict(
                completed=10000,
                bounds=dict(risk_upper=0.03, first=[0.81, 0.86]),
                paired_interval=[0, 0.03],
                means=dict(accepted=0),
            )
            for p in sim.selectors.POLICIES
        }
        for h in d["horizons"]
        for s in sim.SCENARIOS
    }
    report = dict(design=d, results=data)
    assert qualification.evaluate(report)["selected"] == ["paired"]
    data["100/null"]["paired"]["bounds"]["risk_upper"] = 0.06
    assert not qualification.evaluate(report)["selected"]
    data["100/null"]["paired"]["bounds"]["risk_upper"] = 0.02
    data["3/target"]["paired"]["bounds"]["first"] = [0.79, 0.82]
    assert not qualification.evaluate(report)["selected"]
    with pytest.raises(ValueError):
        qualification.archived({})


def test_tied_control_does_not_inherit_other_arms_loss():
    panel = tasks("same", 1)
    data = rows(panel, dict(old=(3, 1), copy=(1, 1), child=(3, 1)))
    assert selection.contrasts(data, "old", "child", panel, 3) == [0]
    with pytest.raises(ValueError):
        selection.contrasts(data[:-1], "old", "child", panel, 3)


def test_qualification_cannot_select_a_challenger_on_volume():
    design = dict(
        stage="final",
        horizons=list(sim.HORIZONS),
        lanes=4,
        useful=0.05,
        noninferiority=0.02,
        saving=0.1,
    )
    results = {
        f"{h}/{name}": {
            p: dict(
                completed=sim.FINAL,
                bounds=dict(risk_upper=0.03, first=[0.85, 0.91]),
                paired_interval=[-0.03, 0.04],
                saving_interval=[0.12, 0.25],
                means=dict(accepted=0),
            )
            for p in sim.selectors.POLICIES
        }
        for h in sim.HORIZONS
        for name in sim.SCENARIOS
    }
    report = dict(design=design, results=results)
    assert qualification.evaluate(report)["selected"] == ["paired"]
    for h in sim.HORIZONS:
        results[f"{h}/mixed"]["sequential"]["paired_interval"] = [-0.01, 0.01]
    assert qualification.evaluate(report)["selected"] == ["paired", "sequential"]
    design["stage"] = "development"
    assert not qualification.evaluate(report)["selected"]
