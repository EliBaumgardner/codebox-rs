"""Frozen-slot replay, exact paired inference, controller accounting and delivery."""

from itertools import product
import pytest

from luna import cli_host, cli_study, controller
from eval_suite import campaign, workers
from paired import delivery, rule, run
from paired.validate import simulate


def test_exact_tails_and_symmetry():
    for x in ([0] * 5, [1] * 5, [0, 1, -2, 3, 1, -1], [-3, 0, 3]):
        signed = [sum(a * b for a, b in zip(x, sign)) for sign in product([-1, 1], repeat=len(x))]
        assert rule.tail(x) == sum(y >= sum(x) for y in signed) / len(signed)
    assert rule.tail([1] * 5) == 1 / 32
    assert rule.tail([0] * 8) == 1


def cases(n=16):
    return [dict(id=str(i), family=str(i), area="audio", protected=i == 0) for i in range(n)]


def observations(n, k, shift):
    return [
        dict(task=str(i), block=b, arm=arm, passed=ok, status="pass" if ok else "fail", tokens=50)
        for i in range(n)
        for b in range(k)
        for arm in ("old", "new")
        for ok in [b % 3 == 0 if arm == "old" else b % 3 == 0 or i < shift and b % 3 == 1]
    ]


def test_one_noisy_decline_is_visible_and_not_an_automatic_veto():
    rows = observations(16, 3, 15)
    rows[-6].update(passed=True, status="pass")
    rows[-5].update(passed=False, status="fail")
    result = rule.assess(cases(), rows)
    assert result["losses"] == ["15"] and result["signal"] == "gain"
    assert result["nominate"] and not result["production_ready"]
    tasks = cases()
    tasks[-1]["protected"] = True
    assert not rule.assess(tasks, rows)["nominate"]
    rows[1]["tokens"] += 1
    assert not rule.assess(cases(), rows)["nominate"]
    rows[1]["hard_failure"] = True
    assert rule.assess(cases(), rows)["signal"] == "veto"


def test_promising_only_and_terminal_look():
    assert rule.assess(cases(), observations(16, 3, 2))["action"] == "continue"
    assert rule.assess(cases(), observations(16, 6, 2))["signal"] == "inconclusive"
    assert rule.assess(cases(), observations(16, 3, 0))["signal"] == "futility"
    with pytest.raises(ValueError):
        rule.assess(cases(), observations(16, 6, 16))
    with pytest.raises(ValueError):
        rule.assess(cases(), observations(16, 2, 1))
    with pytest.raises(ValueError):
        rule.validate([(1, 0.05), (2, 0.05)])
    assert rule.screen([1] * 7, 3, 0.01, False) == "gain"
    assert rule.screen([1] * 7, 3, 0.01, False, proposals=3) == "continue"
    assert rule.screen([-1] * 7, 3, 0.01, False) == "harm"


def test_invalid_unmatched_or_duplicated():
    r = observations(16, 3, 15)
    for bad in [r[:-1], r[:-1] + r[:1], [dict(r[0], tokens=None)] + r[1:]]:
        assert rule.assess(cases(), bad)["signal"] == "invalid"
    t = cases()
    t[1]["family"] = t[0]["family"]
    with pytest.raises(ValueError):
        rule.assess(t, r)


def test_random_order_crosses_over_and_pins_seed():
    a = run.schedule(cases(), rule.STANDARD, 370)
    assert a == run.schedule(cases()[::-1], rule.STANDARD, 370)
    assert a != run.schedule(cases(), rule.STANDARD, 371)
    assert len(a) == len({r["key"] for r in a}) == 16 * 6 * 2
    for task in cases():
        assert [
            i % 2 for i, r in enumerate(a) if r["task"] == task["id"] and r["arm"] == "old"
        ].count(0) == 3


def test_simulation_reproducible():
    assert simulate([0.5] * 16, 0, rule.STANDARD, 18, 40) == simulate(
        [0.5] * 16, 0, rule.STANDARD, 18, 40
    )
    assert simulate([0] * 16, 1, rule.STANDARD, 18, 40)["gain"]["count"] == 40


def test_current_files_and_first_step_are_explicit():
    original = {"a.hpp": "a"}
    state = delivery.request_state({"a.hpp": "b"}, ["a.hpp"], original, 1)
    assert state["changed"] == ["a.hpp"] and state["phase"] == "followup"
    req = {"prompt": "test", "files": original}
    plain, spec = cli_host.worker_prompt(req)
    req["repair_state"] = delivery.request_state(original, ["a.hpp"], original, 0)
    fresh, typed = cli_host.worker_prompt(req)
    assert "FIRST step" in fresh and "FIRST step" not in plain
    assert list(typed["properties"]) == ["operations", "text"]
    assert list(spec["properties"]) == ["text", "operations"]


@pytest.mark.parametrize("arm,expected", [("new", 2), ("old", 1)])
def test_empty_first_action_charged_once_per_call(monkeypatch, tmp_path, arm, expected):
    folder = tmp_path / "case"
    (folder / "workspace").mkdir(parents=True)
    (folder / "workspace" / "a.hpp").write_text("original")
    (folder / "hidden").mkdir()
    task = dict(
        id="a",
        editable=["a.hpp"],
        folder=str(folder),
        prompt="edit",
        sha256=campaign.fingerprint(workers.files(folder)),
    )
    reqs = []

    class Fake:
        def call(self, req, left, check):
            reqs.append(req)
            reply = dict(
                exit=0,
                answer="No change",
                seconds=1,
                events=[
                    dict(type="thread.started", thread_id=str(len(reqs))),
                    dict(
                        type="turn.completed",
                        usage=dict(input_tokens=5, output_tokens=7, cached_input_tokens=0),
                    ),
                ],
            )
            if "repair_state" in req:
                reply.update(repair_state=req["repair_state"], empty_operations=True)
            return reply

    def rig(plan, work, question, call, deadline, evidence):
        call(dict(prompt="edit"))
        return "answered"

    monkeypatch.setattr(cli_study, "codebox", rig)
    d = tmp_path / "logs"
    d.mkdir()
    r = cli_study.trial(dict(delivery="state-aware"), task, arm, d, 5, Fake())
    assert r["calls"] == expected and r["tokens"] == 12 * expected and r["status"] == "missing_edit"
    assert r["edits"] == []
    if arm == "new":
        assert reqs[-1]["repair_state"]["correction"]


def test_ambiguous_grade_requires_a_counterexample(monkeypatch, tmp_path):
    monkeypatch.setattr(workers, "files", lambda tree: {})

    def verify(c, t, tree, b, e):
        return "pass", ["a"]

    monkeypatch.setattr(workers, "verify", verify)
    for log, expected in [("unknown failure", "invalid"), ("check.cpp:3 failed: x", "fail")]:

        def grade(c, t, tree, p):
            p.write_text(log)
            return "fail"

        monkeypatch.setattr(workers, "grade", grade)
        assert (
            controller.grade({"paired_protocol": True}, {"editable": []}, None, {}, tmp_path)[0]
            == expected
        )
        assert controller.grade({}, {"editable": []}, None, {}, tmp_path)[0] == "invalid"


def test_deadline_preserves_unscored_command(tmp_path):
    import subprocess

    task = dict(test_command="sh check.sh && test -f probe.cpp")
    (tmp_path / "check.sh").write_text("exit 0")
    (tmp_path / "probe.cpp").touch()
    cmd = run.job(task)["test_command"]
    subprocess.run(["sh", "-ec", cmd], cwd=tmp_path, check=True)
    (tmp_path / "probe.cpp").unlink()
    assert subprocess.run(["sh", "-ec", cmd], cwd=tmp_path).returncode != 0
