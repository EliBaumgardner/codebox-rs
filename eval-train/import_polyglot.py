"""Import Exercism exercises from an Aider polyglot benchmark checkout into task packs."""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
from pathlib import Path

SUPPORTED_LANGUAGES = ("python", "rust", "cpp")
EXCLUDED_WORKSPACE_DIRS = {".meta", ".docs", ".exercism", "build", "target"}
TIMEOUT_BY_LANGUAGE = {"python": 60, "rust": 300, "cpp": 300}
DOC_FILES = ("introduction.md", "instructions.md", "instructions.append.md")
RUST_IGNORE_RE = re.compile(r"^\s*#\[ignore(\s*=.*)?\]\s*$")
CPP_CMAKE_RE = re.compile(
    r"^\s*get_filename_component\(exercise\s+\$\{CMAKE_CURRENT_SOURCE_DIR\}\s+NAME\)\s*$",
    re.MULTILINE,
)


def _rust_has_dependencies(cargo_toml: Path) -> bool:
    in_deps = False
    for line in cargo_toml.read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if stripped.startswith("["):
            header = stripped.split("#", 1)[0].strip()
            in_deps = header == "[dependencies]"
            continue
        if in_deps and stripped and not stripped.startswith("#"):
            return True
    return False


def _strip_rust_ignores(path: Path) -> None:
    lines = path.read_text(encoding="utf-8").splitlines(keepends=True)
    kept = [line for line in lines if not RUST_IGNORE_RE.match(line)]
    path.write_text("".join(kept), encoding="utf-8")


def _rewrite_cpp_cmake(path: Path, exercise_name: str) -> None:
    text = path.read_text(encoding="utf-8")
    updated = CPP_CMAKE_RE.sub(f"set(exercise {exercise_name})", text)
    path.write_text(updated, encoding="utf-8")


def _match_solutions(
    example_files: list[str],
    solution_files: list[str],
) -> tuple[list[tuple[str, str]] | None, str | None]:
    pairs: list[tuple[str, str]] = []
    for example in example_files:
        suffix = Path(example).suffix
        matches = [s for s in solution_files if Path(s).suffix == suffix]
        if len(matches) != 1:
            return None, f"no single solution file for {example}"
        pairs.append((example, matches[0]))
    return pairs, None


def _build_prompt(
    lang: str,
    exercise_dir: Path,
    solution_files: list[str],
    test_files: list[str],
) -> str:
    parts: list[str] = []
    for doc_name in DOC_FILES:
        doc_path = exercise_dir / ".docs" / doc_name
        if doc_path.is_file():
            text = doc_path.read_text(encoding="utf-8").strip()
            if text:
                parts.append(text)
    sol_list = [s for s in solution_files if not (lang == "rust" and s == "Cargo.toml")]
    solution_str = ", ".join(sol_list)
    tests_str = ", ".join(test_files)
    parts.append(f"Edit {solution_str} so that the tests in {tests_str} pass. Do not change the tests.")
    return "\n\n".join(parts)


def _test_command(lang: str, exercise_name: str, test_files: list[str]) -> str:
    if lang == "python":
        module = Path(test_files[0]).stem
        return f"python3 -m unittest -q {module}"
    if lang == "rust":
        return "cargo test --quiet --offline"
    if lang == "cpp":
        return f"cmake -S . -B build -DEXERCISM_RUN_ALL_TESTS=ON && cmake --build build && ./build/{exercise_name}"
    raise ValueError(f"unsupported language: {lang}")


def _copy_file(src: Path, dst: Path) -> None:
    dst.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(src, dst)


def _import_exercise_with_reason(
    lang: str,
    exercise_dir: Path,
    dest_root: Path,
    split: str,
) -> tuple[Path | None, str | None]:
    if lang not in SUPPORTED_LANGUAGES:
        raise ValueError(f"unsupported language: {lang}")

    config = json.loads((exercise_dir / ".meta" / "config.json").read_text(encoding="utf-8"))
    files = config["files"]
    solution_files: list[str] = files["solution"]
    test_files: list[str] = files["test"]
    example_files: list[str] = files["example"]

    if lang == "rust" and _rust_has_dependencies(exercise_dir / "Cargo.toml"):
        return None, "has dependencies"

    solution_pairs, skip_reason = _match_solutions(example_files, solution_files)
    if solution_pairs is None:
        return None, skip_reason

    name = exercise_dir.name
    task_id = f"{lang}_{name.replace('-', '_')}"
    task_dir = dest_root / task_id
    if task_dir.exists() or task_dir.is_symlink():
        if task_dir.is_dir() and not task_dir.is_symlink():
            shutil.rmtree(task_dir)
        else:
            task_dir.unlink()
    task_dir.mkdir(parents=True, exist_ok=True)

    def _ignore_top_level(dirpath: str, names: list[str]) -> list[str]:
        if os.path.samefile(dirpath, exercise_dir):
            return [n for n in names if n in EXCLUDED_WORKSPACE_DIRS]
        return []

    workspace_dir = task_dir / "workspace"
    shutil.copytree(exercise_dir, workspace_dir, ignore=_ignore_top_level)

    solution_dir = task_dir / "solution"
    solution_dir.mkdir(parents=True, exist_ok=True)
    for example_rel, solution_rel in solution_pairs:
        _copy_file(exercise_dir / example_rel, solution_dir / solution_rel)

    hidden_dir = task_dir / "hidden"
    hidden_dir.mkdir(parents=True, exist_ok=True)
    for test_rel in test_files:
        _copy_file(exercise_dir / test_rel, hidden_dir / test_rel)

    if lang == "rust":
        for test_rel in test_files:
            _strip_rust_ignores(workspace_dir / test_rel)
            _strip_rust_ignores(hidden_dir / test_rel)
    elif lang == "cpp":
        if (exercise_dir / "test").is_dir():
            shutil.copytree(exercise_dir / "test", hidden_dir / "test", dirs_exist_ok=True)
        _copy_file(exercise_dir / "CMakeLists.txt", hidden_dir / "CMakeLists.txt")
        _rewrite_cpp_cmake(workspace_dir / "CMakeLists.txt", name)
        _rewrite_cpp_cmake(hidden_dir / "CMakeLists.txt", name)

    meta = {
        "task_id": task_id,
        "category": "implement_from_spec",
        "language": lang,
        "split": split,
        "permission_mode": "workspace_write",
        "expect_tool_use": True,
        "test_timeout_sec": TIMEOUT_BY_LANGUAGE[lang],
        "test_command": _test_command(lang, name, test_files),
        "prompt": _build_prompt(lang, exercise_dir, solution_files, test_files),
    }
    (task_dir / "task.json").write_text(json.dumps(meta, indent=2) + "\n", encoding="utf-8")
    return task_dir, None


def import_exercise(lang: str, exercise_dir: Path, dest_root: Path, split: str) -> Path | None:
    """Import one exercise into ``dest_root / task_id`` or return None when skipped."""
    task_dir, _ = _import_exercise_with_reason(lang, exercise_dir, dest_root, split)
    return task_dir


def main(argv: list[str] | None = None) -> None:
    """Import exercises from a polyglot benchmark checkout into task packs."""
    parser = argparse.ArgumentParser(description="Import polyglot exercises into task packs.")
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--dest", type=Path, required=True)
    parser.add_argument("--val-per-language", type=int, default=10)
    parser.add_argument("--languages", nargs="+", default=list(SUPPORTED_LANGUAGES))
    args = parser.parse_args(argv)

    total_imported = 0
    total_skipped = 0
    for lang in args.languages:
        practice_dir = args.source / lang / "exercises" / "practice"
        if not practice_dir.is_dir():
            continue
        imported_for_lang = 0
        exercise_dirs = sorted((d for d in practice_dir.iterdir() if d.is_dir()), key=lambda d: d.name)
        for exercise_dir in exercise_dirs:
            split = "val" if imported_for_lang < args.val_per_language else "heldout"
            task_dir, reason = _import_exercise_with_reason(lang, exercise_dir, args.dest, split)
            if task_dir is not None:
                imported_for_lang += 1
                total_imported += 1
                print(f"imported {task_dir.name} {split}")
            else:
                total_skipped += 1
                print(f"skipped {lang}/{exercise_dir.name}: {reason}")

    print(f"total: {total_imported} imported, {total_skipped} skipped")


if __name__ == "__main__":
    main()
