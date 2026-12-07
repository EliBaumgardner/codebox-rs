"""Tests that the token-matrix command passes per-arm turn profiles to the matrix."""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path

import run_eval

EVAL_TRAIN = Path(run_eval.__file__).resolve().parent


class _Stop(Exception):
    pass


def test_parse_turn_profiles_maps_each_arm_to_its_file() -> None:
    parsed = run_eval.parse_turn_profiles(["codebox-rig:always=turn_profiles/always.toml", "codebox-rig:x=/abs/x.toml"])
    assert parsed == {"codebox-rig:always": Path("turn_profiles/always.toml"), "codebox-rig:x": Path("/abs/x.toml")}
    assert run_eval.parse_turn_profiles([]) == {}
    assert run_eval.parse_turn_profiles(None) == {}


def test_parse_turn_profiles_rejects_an_entry_without_an_arm() -> None:
    for bad in ["noequals", "=path.toml", "arm="]:
        try:
            run_eval.parse_turn_profiles([bad])
        except SystemExit as exc:
            assert "--turn-profile" in str(exc)
        else:
            raise AssertionError(f"accepted {bad!r}")


def test_token_matrix_passes_turn_profiles_to_the_matrix(tmp_path: Path) -> None:
    seen = {}

    def _fake_run_token_matrix(**kwargs):
        seen.update(kwargs)
        raise _Stop

    saved_fn, saved_argv = run_eval.run_token_matrix, sys.argv
    run_eval.run_token_matrix = _fake_run_token_matrix
    sys.argv = [
        "run_eval.py",
        "token-matrix",
        "--arms",
        "codebox-rig:always",
        "--models",
        "qwen3-1.7b-local",
        "--turn-profile",
        "codebox-rig:always=turn_profiles/always.toml",
        "--out",
        str(tmp_path / "card.json"),
    ]
    try:
        run_eval.main()
    except _Stop:
        pass
    finally:
        run_eval.run_token_matrix, sys.argv = saved_fn, saved_argv
    assert seen["turn_profiles"] == {"codebox-rig:always": Path("turn_profiles/always.toml")}


def test_always_profile_selects_a_mode_that_mounts_every_tool() -> None:
    text = (EVAL_TRAIN / "turn_profiles" / "always.toml").read_text(encoding="utf-8")
    assert 'mode = "inquiry"' in text


def test_help_lists_the_turn_profile_flag() -> None:
    proc = subprocess.run(
        [sys.executable, str(EVAL_TRAIN / "run_eval.py"), "token-matrix", "--help"], capture_output=True, text=True, check=False
    )
    assert proc.returncode == 0
    assert "--turn-profile" in proc.stdout


if __name__ == "__main__":
    import inspect
    import tempfile

    for name, fn in sorted(globals().items()):
        if name.startswith("test_") and callable(fn):
            if inspect.signature(fn).parameters:
                fn(Path(tempfile.mkdtemp()))
            else:
                fn()
            print(f"ok {name}")
    print("ALL CLI TESTS PASSED")
