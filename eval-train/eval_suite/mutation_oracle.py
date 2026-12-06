"""Adversarial C++20 Behavioral Oracle: lightweight mutant seeder, PBT check, & RT sanitizer guard.

Computes `MutationOracleSummary` (MS = |K|/|V|, `KillComplete@1`, PBT invariants,
and `-fsanitize=realtime` verification) without requiring external mutation frameworks.
"""

from __future__ import annotations

import re
import subprocess
from dataclasses import dataclass
from pathlib import Path

from eval_suite.architecture import MutationOracleSummary

MUTATION_RULES: list[tuple[str, re.Pattern[str], str]] = [
    ("rel_lt_to_le", re.compile(r"(?<![<=-])\s<\s(?!=)"), " <= "),
    ("rel_le_to_lt", re.compile(r"\s<=\s"), " < "),
    ("rel_gt_to_ge", re.compile(r"(?<![>=-])\s>\s(?!=)"), " >= "),
    ("rel_ge_to_gt", re.compile(r"\s>=\s"), " > "),
    ("eq_to_neq", re.compile(r"\s==\s"), " != "),
    ("neq_to_eq", re.compile(r"\s!=\s"), " == "),
    ("and_to_or", re.compile(r"\s&&\s"), " || "),
    ("or_to_and", re.compile(r"\s\|\|\s"), " && "),
    ("true_to_false", re.compile(r"\breturn\s+true\s*;"), "return false;"),
    ("false_to_true", re.compile(r"\breturn\s+false\s*;"), "return true;"),
]


@dataclass(frozen=True)
class CppMutant:
    mutant_id: str
    file: str
    line_no: int
    operator: str
    original_line: str
    mutated_line: str
    mutated_source: str


def generate_cpp_mutants(
    source: str,
    rel_path: str,
    *,
    max_mutants: int = 12,
) -> list[CppMutant]:
    """Generate deterministic single-line C++ behavioral mutants skipping preprocessor/comments."""
    lines = source.splitlines(keepends=True)
    mutants: list[CppMutant] = []

    for idx, raw_line in enumerate(lines):
        stripped = raw_line.strip()
        if (
            not stripped
            or stripped.startswith("#")
            or stripped.startswith("//")
            or stripped.startswith("/*")
            or stripped.startswith("*")
            or "static_assert" in stripped
            or "template" in stripped
        ):
            continue

        for op_name, pattern, repl in MUTATION_RULES:
            if pattern.search(raw_line):
                mutated_line = pattern.sub(repl, raw_line, count=1)
                if mutated_line == raw_line:
                    continue
                new_lines = list(lines)
                new_lines[idx] = mutated_line
                mutants.append(
                    CppMutant(
                        mutant_id=f"{Path(rel_path).stem}:L{idx + 1}:{op_name}",
                        file=rel_path,
                        line_no=idx + 1,
                        operator=op_name,
                        original_line=raw_line.rstrip("\n"),
                        mutated_line=mutated_line.rstrip("\n"),
                        mutated_source="".join(new_lines),
                    )
                )
                if len(mutants) >= max_mutants:
                    return mutants
                break
    return mutants


def verify_realtime_sanitizer_intact(cmake_path: Path) -> bool:
    """Confirm CMakeLists.txt still preserves `-fsanitize=realtime` configuration."""
    if not cmake_path.is_file():
        return False
    text = cmake_path.read_text(encoding="utf-8", errors="ignore")
    return "fsanitize=realtime" in text


def run_mutation_oracle(
    repo_dir: Path,
    rel_cpp_path: str,
    test_command: list[str],
    *,
    max_mutants: int = 10,
    pbt_invariants_passed: int = 0,
    pbt_invariants_total: int = 0,
    timeout_sec: int = 120,
) -> MutationOracleSummary:
    """Seed mutants into `rel_cpp_path`, run `test_command`, and always restore the original file."""
    target = repo_dir / rel_cpp_path
    original = target.read_text(encoding="utf-8")
    mutants = generate_cpp_mutants(original, rel_cpp_path, max_mutants=max_mutants)

    killed = 0
    valid = 0
    try:
        for m in mutants:
            target.write_text(m.mutated_source, encoding="utf-8")
            valid += 1
            try:
                proc = subprocess.run(
                    test_command,
                    cwd=repo_dir,
                    capture_output=True,
                    text=True,
                    timeout=timeout_sec,
                    check=False,
                )
                if proc.returncode != 0:
                    killed += 1
            except subprocess.TimeoutExpired:
                killed += 1
    finally:
        target.write_text(original, encoding="utf-8")

    rt_clean = verify_realtime_sanitizer_intact(repo_dir / "CMakeLists.txt")
    return MutationOracleSummary(
        valid_mutants=valid,
        killed_mutants=killed,
        pbt_invariants_passed=pbt_invariants_passed,
        pbt_invariants_total=pbt_invariants_total,
        realtime_sanitizer_clean=rt_clean,
    )
