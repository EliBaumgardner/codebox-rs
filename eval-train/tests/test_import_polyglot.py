"""Tests that Exercism exercises from the Aider polyglot benchmark become valid task packs.

Needs a checkout of https://github.com/Aider-AI/polyglot-benchmark named by POLYGLOT_DIR.
"""

from __future__ import annotations

import json
import os
from pathlib import Path

import pytest

import import_polyglot
from eval_suite.task_pack import read_task_dirs, validate_task

if not os.environ.get("POLYGLOT_DIR"):
    pytest.skip("POLYGLOT_DIR does not name a polyglot-benchmark checkout", allow_module_level=True)

POLYGLOT = Path(os.environ["POLYGLOT_DIR"])


def _exercise(lang: str, name: str) -> Path:
    return POLYGLOT / lang / "exercises" / "practice" / name


def test_python_exercise_becomes_a_valid_task(tmp_path: Path) -> None:
    task = import_polyglot.import_exercise("python", _exercise("python", "affine-cipher"), tmp_path, "val")
    assert task == tmp_path / "python_affine_cipher"
    meta = json.loads((task / "task.json").read_text(encoding="utf-8"))
    assert meta["task_id"] == "python_affine_cipher"
    assert meta["category"] == "implement_from_spec"
    assert meta["language"] == "python"
    assert meta["split"] == "val"
    assert meta["permission_mode"] == "workspace_write"
    assert meta["expect_tool_use"] is True
    assert meta["test_command"] == "python3 -m unittest -q affine_cipher_test"
    assert meta["test_timeout_sec"] == 60
    assert "affine cipher" in meta["prompt"]
    assert meta["prompt"].endswith("Edit affine_cipher.py so that the tests in affine_cipher_test.py pass. Do not change the tests.")
    assert (task / "workspace" / "affine_cipher.py").is_file()
    assert (task / "workspace" / "affine_cipher_test.py").is_file()
    assert not (task / "workspace" / ".meta").exists()
    assert not (task / "workspace" / ".docs").exists()
    assert (task / "hidden" / "affine_cipher_test.py").is_file()
    assert (task / "solution" / "affine_cipher.py").read_text(encoding="utf-8") == (
        _exercise("python", "affine-cipher") / ".meta" / "example.py"
    ).read_text(encoding="utf-8")
    assert validate_task(task, meta, tmp_path / "check")["valid"] is True


def test_rust_exercise_runs_every_test_and_is_valid(tmp_path: Path) -> None:
    task = import_polyglot.import_exercise("rust", _exercise("rust", "acronym"), tmp_path, "heldout")
    meta = json.loads((task / "task.json").read_text(encoding="utf-8"))
    assert meta["test_command"] == "cargo test --quiet --offline"
    assert meta["test_timeout_sec"] == 300
    assert meta["split"] == "heldout"
    for folder in ("workspace", "hidden"):
        text = (task / folder / "tests" / "acronym.rs").read_text(encoding="utf-8")
        assert "#[ignore]" not in text
        assert "fn " in text
    assert (task / "workspace" / "Cargo.toml").is_file()
    assert (task / "solution" / "src" / "lib.rs").is_file()
    assert validate_task(task, meta, tmp_path / "check")["valid"] is True


def test_rust_exercise_with_dependencies_is_skipped(tmp_path: Path) -> None:
    assert import_polyglot.import_exercise("rust", _exercise("rust", "gigasecond"), tmp_path, "val") is None
    assert not (tmp_path / "rust_gigasecond").exists()


def test_cpp_exercise_builds_and_runs_all_tests(tmp_path: Path) -> None:
    task = import_polyglot.import_exercise("cpp", _exercise("cpp", "all-your-base"), tmp_path, "val")
    meta = json.loads((task / "task.json").read_text(encoding="utf-8"))
    assert meta["test_command"] == (
        "cmake -S . -B build -DEXERCISM_RUN_ALL_TESTS=ON && cmake --build build && ./build/all-your-base"
    )
    assert (task / "hidden" / "all_your_base_test.cpp").is_file()
    assert (task / "hidden" / "test" / "catch.hpp").is_file()
    assert (task / "solution" / "all_your_base.cpp").is_file()
    assert (task / "solution" / "all_your_base.h").is_file()
    assert validate_task(task, meta, tmp_path / "check")["valid"] is True


def test_main_splits_each_language_into_val_and_heldout(tmp_path: Path) -> None:
    source = tmp_path / "src"
    for lang, names in {"python": ["affine-cipher", "beer-song"], "rust": ["acronym", "gigasecond"], "cpp": ["all-your-base"]}.items():
        practice = source / lang / "exercises" / "practice"
        practice.mkdir(parents=True)
        for name in names:
            (practice / name).symlink_to(_exercise(lang, name))
    dest = tmp_path / "tasks"
    import_polyglot.main(["--source", str(source), "--dest", str(dest), "--val-per-language", "1"])
    found = {m["task_id"]: m["split"] for _, m in read_task_dirs(dest, "all")}
    assert found == {
        "python_affine_cipher": "val",
        "python_beer_song": "heldout",
        "rust_acronym": "val",
        "cpp_all_your_base": "val",
    }
