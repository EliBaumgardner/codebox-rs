# Two eval-train test modules fail to collect outside one setup

- **Status:** Open, owner question: both test files are another agent session's untracked work (last touched 2026-12-07 11:08); the fix (a module-level skip when `POLYGLOT_DIR` is unset, and the pytest path in `pyproject.toml`) waits on the owner's say-so to edit them.
- **Priority:** P3. The suite cannot be run green as a whole without knowing which setup it expects.
- **Confidence:** Verified (both runs made; files read)
- **Found:** 2026-12-07. Both test files are untracked; they came from another session's uncommitted work.

## Evidence

- `eval-train/tests/test_import_polyglot.py:15` quote: `POLYGLOT = Path(os.environ["POLYGLOT_DIR"])`. This runs at import, so without `POLYGLOT_DIR` collection stops: `KeyError: 'POLYGLOT_DIR'` and `Interrupted: 1 error during collection`. The module's docstring says it needs a checkout of the Aider polyglot benchmark.
- `eval-train/tests/test_cli_turn_profile.py:9` quote: `import run_eval`. Under `uv run pytest -q tests --ignore=tests/test_import_polyglot.py` it fails: `ModuleNotFoundError: No module named 'run_eval'`. Under `python3 -m pytest -q tests --ignore=tests/test_import_polyglot.py`, which puts the current folder on the path, all 45 tests pass.
- `eval-train/pyproject.toml` has no `[tool.pytest...]` section setting `pythonpath` (`grep -n 'pythonpath\|\[tool.pytest' pyproject.toml` returns nothing).

## What would settle it

Skip the polyglot module when `POLYGLOT_DIR` is unset (a module-level skip instead of a `KeyError`), and set the pytest path in `pyproject.toml`; then both commands above should collect the same tests.
