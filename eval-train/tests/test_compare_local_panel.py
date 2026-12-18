"""Check how the matched panel preserves failed and outstanding assignments."""
from compare_local_panel import publish
from eval_suite.campaign import read


def test_unfinished_report_does_not_infer_a_score(tmp_path):
    meta = dict(
        local_solver_seconds=240,
        repeats=1,
        schedule=["probe", "a", "b"],
        luna={"a": {"old": 2, "new": 3}, "b": {"old": 1, "new": 2}},
    )
    rows = [
        dict(task="probe", status="pass", passed=True, observed_tokens=25),
        dict(task="a", status="missing_edit", passed=False, observed_tokens=200),
    ]
    publish(tmp_path, meta, rows, "running")
    progress = read(tmp_path / "progress.json")
    assert progress["counts"] == {"missing_edit": 1}
    assert progress["unrun"] == ["b"]
    assert progress["observed"] == 200
    assert "All families." not in (tmp_path / "report.md").read_text()
    rows.append(dict(task="b", status="timeout", passed=False, observed_tokens=150))
    publish(tmp_path, meta, rows, "held")
    assert read(tmp_path / "progress.json")["observed"] == 350
    assert "All families." not in (tmp_path / "report.md").read_text()


def test_completed_report_separates_handoff_from_edit_grade(tmp_path):
    names = [str(n) for n in range(48)]
    meta = dict(
        local_solver_seconds=240, repeats=1, schedule=names,
        luna={name: {"old": 1, "new": 2} for name in names},
    )
    rows = [
        dict(task=name, status="pass", passed=True, handoff="needsYou", observed_tokens=100)
        for name in names
    ]
    publish(tmp_path, meta, rows, "complete")
    text = (tmp_path / "report.md").read_text()
    assert "answered passes 0" in text
    assert "Local 48/48" in text and "original 48/144" in text and "state-aware 96/144" in text
