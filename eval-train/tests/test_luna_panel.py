"""Check fixture construction and qualification independently of any inference."""

from collections import Counter
import json
from pathlib import Path

import pytest

import build_luna_panel as builder
import check_luna_panel as checks
from eval_suite import campaign, workers


def test_reproducible_worker_packs(tmp_path):
    root = tmp_path / "panel"
    specs = builder.build(root)
    replica = tmp_path / "replica"
    builder.build(replica)
    assert checks.fingerprint(root) == checks.fingerprint(replica)
    with pytest.raises(FileExistsError):
        builder.build(root)
    assert len(specs) == len({s["family"] for s in specs}) == 48
    assert json.loads((root / "tasks.json").read_text()) == specs
    for area in ("audio", "concurrency", "plugin", "ui", "api", "build"):
        mix = Counter(s["demand"] for s in specs if s["area"] == area)
        assert mix == Counter(integration=2, invariant=4, design=2)

    for spec, task in zip(specs, campaign.load_tasks(root, specs), strict=True):
        name = spec["id"]
        assert task["id"] == name and task["split"] == "evolve"
        assert task["test_command"] == "sh check.sh && sh grade.sh"
        folder = Path(task["folder"])
        controls = root / "controls" / name
        workspace = workers.files(folder / "workspace")
        hidden = workers.files(folder / "hidden")
        assert set(workspace).isdisjoint(hidden)
        assert {"check.cpp", "grade.sh"} <= set(hidden)
        assert {"check.sh", "example.cpp"} <= set(workspace)
        compiler = "clang++" if spec["area"] == "build" else "g++"
        assert task["compiler"] == compiler
        for script in ("workspace/check.sh", "hidden/grade.sh"):
            assert f"{compiler} -std=c++20" in (folder / script).read_text()
        editable = set(spec["editable"])
        assert editable <= set(workspace)
        assert set(task["forbidden_modified_paths"]) == set(workspace) - editable
        review = json.loads((controls / "review.json").read_text())
        assert review["origin"] and review["review"]
        assert review["review"] not in task["prompt"]
        versions = [{k: workspace[k] for k in editable}]
        for path in (folder / "solution", controls / "alt", controls / "bad"):
            answer = workers.files(path)
            assert set(answer) == editable and answer not in versions
            versions.append(answer)


def test_native_check_never_executes_supplied_panel(tmp_path, monkeypatch):
    root = tmp_path / "panel"
    specs = builder.build(root)
    path = root / specs[0]["folder"] / "workspace" / "check.sh"
    path.write_text("exit 0\n")

    def unexpected_grade(*args):
        pytest.fail("tampered panel reached execution")

    monkeypatch.setattr(workers, "grade", unexpected_grade)
    with pytest.raises(ValueError, match="differs"):
        checks.run(root, tmp_path / "evidence")
    path.unlink()
    path.symlink_to(root / "tasks.json")
    with pytest.raises(ValueError, match="symlink"):
        checks.run(root, tmp_path / "evidence")


@pytest.mark.parametrize("fault", ["compile", "no_marker", "invalid", "weak", None])
def test_qualification_needs_runtime_evidence(tmp_path, monkeypatch, fault):
    root = tmp_path / "panel"
    task = builder.pack(root, builder.CASES / "onset_delay.case")
    evidence = tmp_path / "evidence"
    evidence.mkdir()
    public = "example completed\n"
    logs = {
        "starter": ("fail", "example.cpp:5 failed: x\n"),
        "incomplete": ("fail", public + "check.cpp:8 failed: y\n"),
        "reference": ("pass", public + "check completed\n"),
        "alternative": ("pass", public + "check completed\n"),
    }
    if fault == "compile":
        logs["starter"] = ("fail", "example.cpp:1: error: missing dependency\n")
    elif fault == "no_marker":
        logs["alternative"] = ("pass", public)
    elif fault == "invalid":
        logs["incomplete"] = ("invalid", logs["incomplete"][1])
    elif fault == "weak":
        logs["incomplete"] = logs["reference"]

    def grade(config, spec, tree, log):
        assert config["image"] == "fixture-image"
        assert spec["task_id"] == task["id"]
        assert not (tree / "check.cpp").exists()
        code, output = logs[log.stem]
        log.write_text(output)
        return code

    monkeypatch.setattr(workers, "grade", grade)
    row = checks.qualify(root, task, evidence, image="fixture-image")
    assert row["qualified"] == (fault is None)
    assert set(row["controls"]) == set(logs)
    assert row == json.loads((evidence / task["id"] / "results.json").read_text())


def test_case_parser_refuses_inconsistent_edits(tmp_path):
    source = builder.CASES / "onset_delay.case"
    invalid = tmp_path / source.name
    invalid.write_text(source.read_text().replace("@alt\n", "@alt\n@@ other.hpp\n"))
    with pytest.raises(ValueError, match="inconsistent editable files"):
        builder.pack(tmp_path / "out", invalid)
    invalid.write_text(source.read_text().replace("@bad\n", "@alt\n"))
    with pytest.raises(ValueError, match="bad sections"):
        builder.pack(tmp_path / "out", invalid)
