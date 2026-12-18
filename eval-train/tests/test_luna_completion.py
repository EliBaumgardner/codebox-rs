"""Completion reports must distinguish verified behavior, delivery and prose."""

import json

import pytest

from luna import completion, lifetime, production
from promotion.common import fingerprint, write


def saved(dest, status="pass", held=False, response="The public example passed."):
    write(
        dest / "output.jsonl",
        dict(response=response, stop_findings=["gate"] if held else []),
    )
    if status != "missing_edit":
        for name in ("verifier.log", "regrade.log"):
            (dest / name).write_text(
                "example completed\n"
                + ("check completed\n" if status == "pass" else "failed\n")
            )
    return dict(
        status=status,
        edits=[] if status == "missing_edit" else ["x"],
        handoff="held" if held else "answered",
    )


@pytest.mark.parametrize(
    "text",
    [
        "The contract is satisfied.",
        "The example passed. More tests are needed.",
        "The repair remains incomplete.",
    ],
)
def test_answer_content_cannot_decide_correctness(tmp_path, text):
    row = saved(tmp_path, "fail", response=text)
    info = completion.assess("case", row, tmp_path, None)
    assert (
        info["public_example"]
        and info["review_answer"]
        and not info["verified_delivery"]
    )
    assert info["answer_digest"] == fingerprint(text)
    assert info["issues"] == ["failed_grade"]


def test_held_pass_is_never_delivered(tmp_path):
    row = saved(tmp_path, held=True)
    r = completion.assess("case", row, tmp_path, None)
    assert not r["verified_delivery"] and not r["review_answer"]
    assert r["functional_grade"] == "pass"
    with pytest.raises(ValueError, match="drift"):
        completion.assess("case", dict(row, handoff="answered"), tmp_path, None)


def test_missing_edit_remains_missing(tmp_path):
    r = completion.assess(
        "analysis_handoff", saved(tmp_path, "missing_edit"), tmp_path, None
    )
    assert not r["public_example"] and r["review_answer"]
    assert r["issues"] == ["missing_edit"] and r["loader_check"] is None


def test_regrade_evidence_required(tmp_path):
    row = saved(tmp_path)
    assert completion.assess("case", row, tmp_path, None)["verified_delivery"]
    (tmp_path / "regrade.log").write_text("example completed\n")
    with pytest.raises(ValueError, match="inconsistent"):
        completion.assess("case", row, tmp_path, None)


@pytest.mark.parametrize(
    "checks,expected",
    [
        (["pass", "pass"], True),
        (["pass", "retained after poll"], False),
        (["retained on replacement"] * 2, False),
        (["unresolved"] * 2, False),
    ],
)
def test_supplemental_status_never_overwrites_grade(
    tmp_path, monkeypatch, checks, expected
):
    readings = iter(checks)
    monkeypatch.setattr(lifetime, "observe", lambda image, dest: next(readings))
    row = saved(tmp_path)
    info = completion.assess("analysis_handoff", row, tmp_path, "image")
    assert info["functional_grade"] == "pass" and info["verified_delivery"] is expected
    assert info["review_answer"] is not expected
    assert next(readings, None) is None


def test_no_unisolated_or_incompatible_checker(tmp_path):
    with pytest.raises(ValueError, match="isolated"):
        lifetime.observe(None, tmp_path)
    (tmp_path / "context.hpp").write_text("different type")
    with pytest.raises(ValueError, match="API"):
        lifetime.observe("sha256:" + "a" * 64, tmp_path)


def test_signed_operator_includes_bound_outcome(tmp_path, monkeypatch):
    plan = dict(
        controller="pinned",
        binary={"binary": "placeholder"},
        delivery="state-aware",
        release={"binary": "hash"},
        tasks=[dict(id="case", folder=str(tmp_path))],
        schedule=[dict(key="case.0.A")],
        call_limit=6,
        cli={},
        image="isolated",
    )
    (tmp_path / "workspace").mkdir()
    write(tmp_path / "plan.json", plan)
    dest = tmp_path / "trials/case.0.A"
    row = dict(saved(dest), calls=1, tokens=10)
    write(dest / "request-0.json", dict(repair_state=dict(correction=False)))
    write(dest / "cli-0.json", {})
    monkeypatch.setattr(production.transport, "version", lambda: "pinned")
    monkeypatch.setattr(production, "digest", lambda path: "hash")
    monkeypatch.setattr(production.report, "ledger", lambda *args: [row])
    monkeypatch.setattr(
        production.workers, "verify", lambda *args: ("pass", row["edits"])
    )
    result = production.execute(tmp_path, fingerprint(plan), False)
    assert result["completion"]["verified_delivery"]
    assert production.execute(tmp_path, fingerprint(plan), False) == result
    (dest / "output.jsonl").write_text(json.dumps(dict(response="different text")))
    with pytest.raises(ValueError, match="inputs changed"):
        production.execute(tmp_path, fingerprint(plan), False)


def test_mixed_failure_keeps_diagnostic_distinct(tmp_path, monkeypatch):
    row = saved(tmp_path)
    monkeypatch.setattr(lifetime, "audit", lambda *args: "samples on failure")
    r = completion.assess("analysis_handoff", row, tmp_path, "test")
    assert r["issues"] == ["invalid_failure_result"]
    assert r["review_answer"] and not r["verified_delivery"]
    assert r["loader_check"] == "samples on failure"


def test_native_check_precedes_tracking(tmp_path, monkeypatch):
    (tmp_path / "context.hpp").write_text(lifetime.ALIAS)
    (tmp_path / "loader.hpp").touch()
    (tmp_path / "deliver.cpp").touch()
    monkeypatch.setattr(lifetime, "digest", lambda p: lifetime.CONTEXT)

    def mixed(config, task, tree, log):
        assert (tree / "context.hpp").read_text() == lifetime.ALIAS
        log.write_text("samples on failure\n")
        return "fail"

    monkeypatch.setattr(lifetime.workers, "grade", mixed)
    assert lifetime.observe("sha256:" + "a" * 64, tmp_path) == "samples on failure"
