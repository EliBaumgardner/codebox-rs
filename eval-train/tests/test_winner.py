"""A development winner must survive the same decision on scored and simulated rows."""

from itertools import product
from types import SimpleNamespace

import pytest
from promotion.common import read, write
from rrsi import control_paths, controller, simulation, winner, winner_native
from rrsi.validation_receipts import AREAS
from test_rrsi import rows, tasks


@pytest.mark.parametrize(
    "diff", [(0, 0), (3, 1, -1, 0), (2, 2, 2, -3), (3, 3, 6, 2, -1), (-3, -3)]
)
def test_tail_matches_enumeration(diff):
    signs = list(product((-1, 1), repeat=len(diff)))
    hits = sum(sum(a * b for a, b in zip(diff, s)) >= sum(diff) for s in signs)
    assert winner.probability(diff) == hits / len(signs)


def test_contract():
    design = winner.Design((18, 18, 24), 180, 52, 60)
    assert design.capacity(8) == 2535
    assert winner.Design((), 258, 78, 210).capacity(1) == 2436
    with pytest.raises(ValueError):
        design.capacity(3)
    with pytest.raises(ValueError):
        winner.Design((), 7, 2, 3)
    with pytest.raises(ValueError):
        winner.Design((), 6, 1, 3, "half", ("api", "api"))
    with pytest.raises(ValueError):
        winner.choose(
            SimpleNamespace(trial_limit=100, tolerance=0),
            ["a"],
            winner.Design((), 258, 78, 210),
        )


def test_price_and_gain_are_separate():
    old = winner.Grade((1,) * 60, 600)
    better = winner.Grade((2,) * 10 + (1,) * 50, 650)
    assert not winner.assess(old, better, winner.Design((), 60, 2, 3), 0)["holds"]
    assert winner.assess(old, better, winner.Design((), 60, 2, 3, price="raw"), 0)[
        "holds"
    ] == ["price"]
    assert (
        "aggregate" in winner.assess(old, old, winner.Design((), 60, 2, 3), 0)["holds"]
    )
    assert (
        "price"
        in winner.assess(
            old, winner.Grade(better.counts, 701), winner.Design((), 60, 2, 3), 0
        )["holds"]
    )


@pytest.mark.parametrize("bad", ["missing", "duplicate", "grade", "cap"])
def test_grades_reject_incomplete_or_bad_evidence(bad):
    panel = [dict(tasks("a", 1, "val")[0], area="api")]
    data = [
        dict(r, verified_delivery=r["passed"]) for r in rows(panel, {"a": (2, 100)})
    ]
    if bad == "missing":
        data.pop()
    elif bad == "duplicate":
        data.append(data[0])
    elif bad == "cap":
        data[0]["tokens"] = 201
    else:
        data[0]["verified_delivery"] = False
    with pytest.raises(ValueError):
        winner_native.grades(panel, ["a"], data, 200)


@pytest.mark.parametrize("early", ["concentrated", "clone"])
def test_controller_from_evolve_to_independent_win(tmp_path, monkeypatch, early):
    r = control_paths.Scripted(early, tmp_path).scoped()
    lane = "stability_recursive"
    r.study["config"]["scope"] = "development"
    r.study["config"]["budgets"]["winner"] = dict(trials=426)
    panels = {
        "primary": [
            dict(t, area=AREAS[i // 10])
            for i, t in enumerate(tasks("primary", 60, "val"))
        ],
        "protected": tasks("guard", 1, "retention"),
    }
    panels.update({a: [dict(t, area=a) for t in tasks(a, 10, "val")] for a in AREAS})
    path = tmp_path / "manifest.json"
    write(
        path,
        dict(
            lane=lane,
            rounds=[0],
            panels=panels,
            design=dict(stages=[], primary=60, recheck=10, protected=3),
        ),
    )
    monkeypatch.setattr(winner_native.campaign, "load_tasks", lambda root, spec: spec)
    r.study["finalist"] = winner_native.load(path, r.study["lanes"], 3)
    for task in r.plan["tasks"] + sum(r.study["blocks"], []):
        task.update(editable=["input.hpp"], prompts=["fix"])
    controller.groups(r.plan, r.study["blocks"], None, sum(panels.values(), []), [])
    states, _ = controller.evolve(r, 1 / 3, 0.05)
    assert states[lane]["parent"] == "H0" and not states[lane]["accepted"]
    child = states[lane]["shortlist"][0]
    labels = []

    def measure(label, bucket, panel, arms, seed):
        assert (
            bucket == "winner" and read(tmp_path / "winner-lock.json")["name"] == child
        )
        labels.append(label)
        data = []
        for i, t in enumerate(panel):
            control = 3 if t["protected"] else 1
            gain = int(label == "winner/primary" and i % 7 == 0)
            data.extend(rows([t], {"H0": (control, 100), child: (control + gain, 102)}))
        return [dict(row, verified_delivery=row["passed"]) for row in data]

    r.measure = measure
    outcome = controller.conclude(r, states)
    assert outcome["decision"] == "retain" and outcome["production"] is False
    result = outcome["development_winner"]
    assert (
        result["accepted"]
        and result["successes"] == [60, 69]
        and result["delta"] == 0.05
    )
    assert labels == [
        "winner/protected",
        "winner/primary",
        "winner/" + result["weakest"],
    ]
    r.arms[child]["sha256"] = "drift"
    with pytest.raises(ValueError, match="inputs changed"):
        controller.conclude(r, states)


def test_no_retry_after_protected_failure():
    locked = []
    design = winner.Design((6,), 6, 1, 3)
    grades = {
        "H0": winner.Grade((1,) * 6, 10),
        "a": winner.Grade((3,) * 6, 10),
        "b": winner.Grade((2,) * 6, 10),
    }
    provider = SimpleNamespace(
        trial_limit=200,
        tolerance=0.1,
        screen=lambda *args: grades,
        freeze=locked.append,
        protect=lambda *args: False,
    )
    result = winner.choose(provider, ["a", "b"], design)
    assert (
        locked == ["a"]
        and result["holds"] == ["protected failure"]
        and not result["accepted"]
    )


def test_repeated_loss_and_target_margin():
    old = winner.Grade((1,) * 60, 600)
    better = winner.Grade((2,) * 10 + (0,) + (1,) * 49, 600)

    def run(loss, targeted):
        design = (
            winner.Design((), 60, 50, 3, "half", ("api", "ui"))
            if targeted
            else winner.Design((), 60, 50, 3)
        )
        provider = SimpleNamespace(
            trial_limit=700,
            tolerance=0.05,
            high=0.35,
            freeze=lambda name: None,
            protect=lambda *args: True,
            primary=lambda *args: (old, better),
            recheck=lambda *args: (
                winner.Grade((1,) * 50, 500),
                winner.Grade((0,) * loss + (1,) * (50 - loss), 500),
            ),
        )
        return winner.choose(provider, ["candidate"], design)

    assert run(1, False)["holds"] == ["repeated decline"]
    assert run(1, True)["accepted"]
    assert not run(4, True)["accepted"]


def test_frozen_slot_cannot_erase_prior_hard_failure():
    panel = tasks("protected", 1, "retention")
    clean = rows(panel, {"child": (3, 50)})
    assert winner_native.admissible(clean, panel, None, 100)
    assert not winner_native.admissible(clean, panel, None, 49)
    assert not winner_native.admissible(clean, panel, dict(signal="harm", holds=[]), 100)
    assert not winner_native.admissible(
        clean, panel, dict(signal="gain", holds=["over reference budget"]), 100
    )
    clean[0]["passed"] = False
    assert not winner_native.admissible(clean, panel, None, 100)


def test_incomplete_pool_keeps_incumbent(tmp_path):
    runtime = control_paths.Scripted("clone", tmp_path).scoped()
    runtime.study["config"]["scope"] = "development"
    runtime.study["finalist"] = dict(lane="stability_recursive", rounds=[0, 1])
    outcome = controller.conclude(runtime, {"stability_recursive": dict(accepted=[])})
    assert outcome["development_winner"]["holds"] == ["incomplete eligible pool"]
    assert not (tmp_path / "winner-lock.json").exists()


def test_no_duplicate_starts():
    row = dict(
        spec=dict(starts=10, seed=1),
        counts=dict(n=10, accepted=5, useful=5, unsafe=0, selected_good=8, harmful=0),
    )
    with pytest.raises(ValueError, match="overlapping"):
        simulation.winner_results([row, row], {}, None)
