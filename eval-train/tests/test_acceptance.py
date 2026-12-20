"""The large-panel policy is separately versioned from the historical stored decision."""

from math import isclose

import pytest

from rrsi import acceptance as rule, acceptance_runner as runner, acceptance_audit as audit
from rrsi import objectives, controller, qualification
from rrsi.validation_receipts import AREAS


def test_no_cheap_qualification_by_changing_alpha():
    for h in rule.HORIZONS:
        assert isclose(sum(rule.allocation(h, i) for i in range(h)) * 2, 0.05)
    with pytest.raises(ValueError):
        rule.allocation(3, 3)
    assert audit.power_ceiling(48, 0.05) == pytest.approx(0.20095076106829)


def test_real_bank_fails_supply_and_overhead():
    stock = dict.fromkeys(AREAS, 8)
    result = rule.preflight(4096, 3, stock, 200000, 0, 123)
    assert set(result["shortfall"].values()) == {4232}
    assert result["reservation"] == 76320 * 200000 + 123
    assert not result["feasible"]
    exact = dict.fromkeys(AREAS, 4240)
    assert rule.preflight(4096, 3, exact, 1, 76320, 0)["feasible"]
    assert not rule.preflight(4096, 3, exact, 1, 76320, 1)["feasible"]


@pytest.mark.parametrize("h", [3, 10, 25, 50, 100])
def test_exact_boundary_agrees_with_existing_sign_test(h):
    pytest.importorskip("scipy")
    import reach

    a = rule.allocation(h, h - 1)
    for d, cut in enumerate(rule.critical(120, a)):
        assert reach.sign_p(int(cut - 1), int(d - cut + 1)) > a
        if cut <= d:
            assert reach.sign_p(int(cut), int(d - cut)) <= a


def test_real_controller_and_early_cut_agree():
    pytest.importorskip("scipy")
    results = audit.exercise(256, "fixture")
    assert results["protected"]["stopped"]["families_read"] == 1
    assert results["loss"]["stopped"]["unstarted"] >= 5 * 256
    assert results["gain"]["full"]["decision"] == "nominate"
    assert not results["gain"]["full"]["inherit"]


def test_no_aggregate_trade_for_hidden_regression():
    pytest.importorskip("scipy")

    def judge(w, lost, root=(100,) * 6, charge=100, active=True):
        return rule.decide(
            w,
            lost,
            root,
            3000,
            100,
            charge,
            n=1000,
            horizon=100,
            round_index=0,
            complete=True,
            screened=active,
            spend=charge + 200,
            ceiling=500,
        )

    assert judge([180] * 6, [100] * 6)
    assert not judge([100] + [200] * 5, [120] + [100] * 5)
    assert not judge([180] * 6, [100] * 6, root=[-1] + [100] * 5)
    assert not judge([180] * 6, [100] * 6, charge=130)
    assert not judge([180] * 6, [100] * 6, active=False)
    with pytest.raises(ValueError):
        judge([950] * 6, [100] * 6)


def test_untrusted_version_and_duplicate_families_fail():
    lock = objectives.seal(dict(policy="area-confirmation-v1", version="different"))
    with pytest.raises(ValueError, match="implementation"):
        controller.confirm_delivery(lock, lock["sha256"], [])
    with pytest.raises(ValueError, match="changed"):
        controller.confirm_delivery(dict(lock, version=qualification.version()), lock["sha256"], [])
    identities = dict.fromkeys(
        (
            "root",
            "parent",
            "worker",
            "provider",
            "observer",
            "scorer",
            "source",
            "policy",
            "operator",
        ),
        "fixture",
    )
    identities["child"] = "candidate"
    case = dict(
        family="A",
        area="api",
        phase="confirmation",
        lineage=["same"],
        state="s",
        exposed=False,
        regression_only=False,
    )
    with pytest.raises(ValueError, match="related family"):
        runner.prepare(4096, 3, 0, [case, dict(case, family="B")], identities, 0, 20, 1, "fixture")
    with pytest.raises(ValueError, match="exposed"):
        runner.prepare(4096, 3, 0, [dict(case, exposed=True)], identities, 0, 20, 1, "fixture")


def test_insufficient_evidence_never_reads_outcomes():
    identities = dict.fromkeys(
        (
            "root",
            "parent",
            "worker",
            "provider",
            "observer",
            "scorer",
            "source",
            "policy",
            "operator",
        ),
        "fixture",
    )
    identities["child"] = "candidate"
    status = runner.prepare(4096, 3, 0, [], identities, 0, 200000, 0, "fixture")
    assert status["decision"] == "insufficient" and status["dispatch"] is False


def test_broken_replay_is_not_a_hold():
    row = dict(family="x", area="api", phase="protected", state="s")
    lock = objectives.seal(
        dict(
            policy="area-confirmation-v1",
            version=qualification.version(),
            identities={},
            planner=objectives.digest(runner.Path(runner.__file__)),
            schedule=[row],
            token_cap=10,
            ceiling=100,
        )
    )
    with pytest.raises(ValueError, match="drift"):
        runner.replay(lock, lock["sha256"], lambda a: None)
    arm = dict(complete=True, state="s", attempt="duplicate", tokens=1, verified=True)
    with pytest.raises(ValueError, match="invalid attempt"):
        runner.replay(
            lock, lock["sha256"], lambda a: dict(a, identities={}, root=arm, parent=arm, child=arm)
        )


def test_disk_observer_sees_transient_write_and_removal(tmp_path):
    import sys

    if sys.platform != "linux":
        pytest.skip("inotify witness runs on the PC evaluator")
    from rrsi.route_checks import DiskWitness

    observer = DiskWitness(tmp_path)
    (tmp_path / "fresh.txt").write_text("temporary")
    (tmp_path / "fresh.txt").unlink()
    assert observer.finish() == {"fresh.txt"}


def test_near_identical_permission_controls():
    from rrsi.route_checks import reply

    assert reply(True, "denied") == reply(True, "allowed")
    assert reply(True, "alias")["tool_calls"][0]["arguments"]["path"] == "./fresh.txt"
