"""Regression controls for frozen post-edit diagnostics. Never call a provider."""

import json
from pathlib import Path

import pytest

import public_witness as witness
from luna import contract_review
from promotion.common import fingerprint
from retained_review import assess
from review_recovery import approved_actions, stub


def state():
    files = {"test.hpp": "new", "example.cpp": "locked", "check.sh": "locked"}
    base = dict(files, **{"test.hpp": "before"})
    task = dict(editable=["test.hpp"])
    spec = dict(
        workspace=fingerprint(base),
        failures=["Hold the captured owner"],
        source="int main() {return 40;}",
    )
    req = dict(
        mode="codebox",
        files=files,
        repair_state=dict(phase="followup", changed=["test.hpp"]),
        prompt='[TOOL_CALL id=a name=shell] {"command":"sh check.sh"}\n'
        "[TOOL_RESULT id=a name=shell status=OK]\nexample completed\n[exit code 0]\n[/TOOL_RESULT]\n"
        "## The message to answer\nRepair the callback",
    )
    return req, base, task, spec


def test_verification_runs_once_per_snapshot(monkeypatch):
    req, base, task, spec = state()
    seen = set()
    calls = []

    def run(*args, **kwargs):
        calls.append(args)
        return dict(status="observed")

    monkeypatch.setattr(contract_review, "check", run)
    first, record = assess(req, base, task["editable"], [spec], seen)
    assert first == req and record["checks"] == [dict(status="observed")]
    assert assess(req, base, task["editable"], [spec], seen) == (req, None)
    req["files"]["test.hpp"] = "newer"
    again, _ = assess(req, base, task["editable"], [spec], seen)
    assert "limits" in again["prompt"] and len(calls) == 2


def test_public_witness_exposes_only_failing_example(monkeypatch):
    req, base, task, spec = state()
    passing = dict(spec, source="int main(){return 0;}")

    def run(image, files, test, seconds):
        if test == passing:
            return dict(status="observed")
        return dict(status="mismatch", finding=spec["failures"][0])

    monkeypatch.setattr(contract_review, "check", run)
    sent, summary = witness.feedback(req, base, task, [passing, spec], set())
    assert [x["status"] for x in summary["checks"]] == ["observed", "mismatch"]
    assert "code 40" in sent["prompt"] and spec["source"] in sent["prompt"]
    assert passing["source"] not in sent["prompt"] and sent["files"] == req["files"]


def test_no_missing_evidence_or_scope_drift(monkeypatch):
    req, base, task, spec = state()
    monkeypatch.setattr(contract_review, "check", lambda *a, **k: dict(status="timeout"))
    with pytest.raises(ValueError, match="missing"):
        witness.feedback(req, base, task, [spec], set())
    req["files"]["check.sh"] = "changed"
    with pytest.raises(ValueError, match="drift"):
        witness.feedback(req, base, task, [spec], set())


@pytest.mark.parametrize(
    "name,args",
    [
        ("shell", {"command": "sh grade.sh"}),
        ("write", {"path": "example.cpp"}),
        ("read", {"path": "../other"}),
        ("unregistered", {}),
    ],
)
def test_operation_scope(name, args):
    req, base, task, _ = state()
    result = stub(
        req, json.dumps(dict(text="blocked", tool_calls=[dict(name=name, arguments=args)]))
    )
    with pytest.raises(ValueError, match="unexpected worker"):
        approved_actions(result, task, base)


def test_self_release_does_not_read_a_capture_after_reset():
    body = (Path(__file__).parents[1] / "tests/fixtures/public_review/self_release.cpp").read_text()
    after = body.partition("lease->reset();")[2].partition("});")[0]
    assert "observed.expired()" in after and "owner" not in after


def test_memory_preserves_tradeoff_and_reuses_exact_state(monkeypatch):
    from behavior_memory import BehaviorMemory

    req, base, task, spec = state()
    first = dict(spec, failures=["Preserve the mutable counter"])
    memory = BehaviorMemory(base, task["editable"], [first, spec])
    calls = []

    def run(image, files, check, seconds):
        calls.append(files["test.hpp"])
        if (files["test.hpp"] == "new") == (check == first):
            return dict(status="mismatch", finding=check["failures"][0])
        return dict(status="observed")

    monkeypatch.setattr(contract_review, "check", run)
    memory.observe(req)
    changed = dict(req, files={**req["files"], "test.hpp": "other"})
    text, report = memory.observe(changed)
    assert not report["repeat"]
    assert "Current version passed. Earlier version FAILED" in text["prompt"]
    assert (
        "Current version FAILED. Expected Hold the captured owner. Earlier version passed"
        in text["prompt"]
    )
    again, report = memory.observe(req)
    assert report["repeat"] and "exactly repeat" in again["prompt"]
    assert calls == ["new", "new", "other", "other"]
    assert "return 40" not in again["prompt"]


def test_unstable_evidence_cannot_enter_memory(monkeypatch):
    from behavior_memory import BehaviorMemory

    req, base, task, spec = state()
    memory = BehaviorMemory(base, task["editable"], [spec])
    monkeypatch.setattr(contract_review, "check", lambda *a, **kw: dict(status="unavailable"))
    with pytest.raises(ValueError, match="incomplete"):
        memory.observe(req)
    assert not memory.states
    spec["source"] = "replaced"
    with pytest.raises(ValueError, match="suite drift"):
        memory.observe(req)


def test_behavioral_oscillation_does_not_need_a_byte_match():
    import behavior_memory as memory

    success = dict(status="observed")
    state = dict(status="mismatch", finding="Lost state")
    lifetime = dict(status="mismatch", finding="Released owner")
    result = memory.assessment([[state, success], [success, lifetime]], [state, success])
    assert result == dict(hold=True, lost=[1], repeated=True)
    assert not memory.assessment([[state, success]], [lifetime, success])["repeated"]


def test_a_green_grade_cannot_erase_a_retention_loss():
    from behavior_memory import retention_verdict

    good = ["observed", "observed"]
    bad = ["observed", "mismatch"]
    assert retention_verdict(True, good, good)["accepted"]
    assert not retention_verdict(False, good, good)["accepted"]
    assert not retention_verdict(True, bad, good)["accepted"]
    assert not retention_verdict(True, [], [])["accepted"]
    assert retention_verdict(True, bad, bad, [good]) == dict(
        accepted=False, reason="regression", lost=[2]
    )


def test_cap_stop_is_recorded_without_grading_an_absent_submission(monkeypatch, tmp_path):
    from types import SimpleNamespace
    from promotion.common import read
    import review_recovery as rr
    import recovery_receipts

    window = SimpleNamespace(
        out=tmp_path / "slots",
        root=tmp_path,
        case="test",
        task={"id": "test"},
        host=True,
        lock={},
        arm="notice",
        tokens=42,
        budget={"tokens": 42},
    )
    monkeypatch.setattr(rr.cli_study, "trial", lambda *a: dict(status="invalid", tokens=44))
    monkeypatch.setattr(rr.completion, "assess", lambda *a: pytest.fail("unserved request graded"))
    monkeypatch.setattr(
        recovery_receipts, "reconcile", lambda *a: dict(status="invalid", passed=False, tokens=42)
    )
    result = rr.trial({}, window)
    assert not result["passed"] and read(window.out / "closed.json") == result
    assert not (window.out / "delivery.json").exists()
    window.out = tmp_path / "drift"
    monkeypatch.setattr(
        recovery_receipts, "reconcile", lambda *a: dict(status="invalid", tokens=43)
    )
    with pytest.raises(ValueError, match="unreconciled"):
        rr.trial({}, window)
