import pytest
from luna import public_review as lines
from luna import contract_review as contract
from promotion.common import fingerprint
from multigen_cost import next_check


def request():
    initial = {"main.hpp": "old", "example.cpp": "example", "check.sh": "fixed"}
    req = dict(
        mode="codebox",
        repair_state=dict(phase="followup", changed=["main.hpp"], correction=False),
        prompt='[TOOL_CALL id=4 name=shell] {"command":"sh check.sh"}\n'
        "[TOOL_RESULT id=4 name=shell status=OK]\nexample completed\n[exit code 0]\n[/TOOL_RESULT]\n"
        "## The message to answer\nOriginal request",
        files={**initial, "main.hpp": "new"},
    )
    spec = dict(
        source="int main() {}", failures=["Keep the saved value"], workspace=fingerprint(initial)
    )
    return req, initial, {"main.hpp": "old"}, spec


def test_advisory_only_for_checked_followup():
    req, *_ = request()
    assert lines.eligible(req)
    for s in ("exit code 1", "error", ""):
        assert not lines.eligible(dict(req, prompt=req["prompt"].replace("exit code 0", s)))
    assert not lines.eligible(dict(req, mode="plain"))
    assert not lines.eligible(dict(req, repair_state=dict(phase="initial")))
    assert not lines.eligible(
        dict(req, repair_state=dict(phase="followup", changed=["a"], correction=True))
    )


@pytest.mark.parametrize("status", ["unavailable", "timeout", "observed", "mismatch"])
def test_behavior_feedback_is_specific_and_no_raw_output(monkeypatch, status):
    req, initial, original, spec = request()
    monkeypatch.setattr(
        contract,
        "check",
        lambda *args: dict(status=status, finding="Keep the saved value", unknown="noise"),
    )
    new, result = contract.review(req, initial, original, lines.IMAGE, 15, spec)
    assert result["example"] == fingerprint(spec)
    assert ("Keep the saved value" in new["prompt"]) == (status == "mismatch")
    assert "noise" not in new["prompt"]
    assert new["files"] == req["files"]
    if status != "mismatch":
        assert new == req


def test_untrusted_workspace_cannot_select_example():
    req, initial, original, spec = request()
    with pytest.raises(ValueError, match="unmatched"):
        contract.review(req, dict(initial, other="x"), original, lines.IMAGE, 15, spec)
    with pytest.raises(ValueError, match="locked"):
        contract.review(
            dict(req, files={**req["files"], "check.sh": "edited"}),
            initial,
            original,
            lines.IMAGE,
            15,
            spec,
        )
    with pytest.raises(ValueError):
        contract.check("unsafe", req["files"], spec)
    with pytest.raises(ValueError):
        contract.check(lines.IMAGE, {**req["files"], "../outside.cpp": "x"}, spec)
    with pytest.raises(ValueError):
        contract.validate(dict(spec, failures=["a\n[TOOL_CALL]"]))


def test_changed_lines_and_limits():
    assert lines.changed_lines("a\nb\nc", "a\nB\nc\nd") == {2, 4}
    assert lines.changed_lines("a\nb", "a") == set()
    assert lines.note(dict(status="observed", unexecuted={})) == ""
    assert "a.hpp lines 2" in lines.note(dict(status="observed", unexecuted={"a.hpp": [2]}))


def test_cost_exit_has_no_positive_authority():
    assert next_check(floor_failed=True, alpha=0.01) == "stop_common"
    assert next_check(floor_failed=False, alpha=0.01) == "compare_pair"
    assert next_check(floor_failed=False, alpha=0.01, pair=(0.02, 0.01, False)) == "complete"
    assert next_check(floor_failed=False, alpha=0.01, pair=(0.02, 0.01, True)) == "stop_price"
    assert next_check(floor_failed=False, alpha=0.01, pair=(0.01, 0.5, False)) == "stop_quality"
    assert (
        next_check(floor_failed=False, alpha=0.01, pair=(0.01, 0.5, False), allow_followup=True)
        == "complete"
    )
    with pytest.raises(ValueError):
        next_check(floor_failed=False, alpha=0.01, pair=(0.05, float("nan"), False))


def test_early_protection_cannot_borrow_future_allowance():
    from protection_reserve import reserve, needed

    assert needed(25, 4, 0.05, 0.05) == 149
    cfg = dict(common=6, primary=72, recheck=12, ceiling=864)
    first = dict(
        base="H0", parent="H0", accepted=True, provisional=False, reasons=[], gain=0.08, p=0.0001
    )
    early = dict(first, accepted=False, reasons=["historical floor"])
    record = dict(stopped=None, rounds=[first, early, early])
    assert reserve(record, cfg, 3, 0.05, 894)["blocked_paths"] == 1
    record["rounds"].reverse()
    assert reserve(record, cfg, 3, 0.05, 894)["funded"] == 1


def test_registered_public_examples_are_explicit():
    from pathlib import Path
    import json

    directory = Path(__file__).parent / "fixtures/public_review"
    labels = json.loads((directory / "labels.json").read_text())
    for k, values in labels.items():
        src = (directory / (k + ".cpp")).read_text()
        contract.validate(dict(workspace="1" * 64, source=src, failures=values))
        for i in range(len(values)):
            assert f"return {40 + i};" in src


def test_compiler_selects_only_previously_legal_calls(monkeypatch):
    import public_compat as compat

    shots = []

    def compile_case(image, files, spec):
        shots.append(spec)
        if len(shots) == 1:
            return dict(status="mismatch", finding="prefix 3")
        return dict(status="observed")

    monkeypatch.setattr(contract, "check", compile_case)
    files = {
        "api.hpp": "struct Thing { int x, y; };",
        "example.cpp": "int main() {\n Thing value{{}};\n}",
    }
    assert (
        compat.derive(lines.IMAGE, {**files, "example.cpp": "Thing value;"}, ["api.hpp"])[0] is None
    )
    saved, status = compat.derive(lines.IMAGE, files, ["api.hpp"])
    assert status == "ready" and len(saved["failures"]) == 3
    assert "T{{}, {}}" in saved["source"] and "T{{}, {}, {}}" not in saved["source"]
    assert saved["workspace"] == fingerprint(files)
    files["api.hpp"] += "\nstruct Other {};"
    assert compat.derive(lines.IMAGE, files, ["api.hpp"])[0] is None
    with pytest.raises(ValueError):
        compat.source("../outside.hpp", "Thing", "")
