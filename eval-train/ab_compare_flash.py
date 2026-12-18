"""Paired A/B Benchmark: Raw Model (Without Harness) vs `codebox-rig` (With Rust Harness).

Measures a multi-metric scorecard across live `SequenceTree` audit tasks:
  - Wall-clock latency (seconds)
  - Output verbosity (`output_chars`, estimated output tokens)
  - Citation line precision (`citations_valid_line / citations_total`)
  - Verbatim quote accuracy (checks backticked code snippets on cited lines against disk)
  - Ground-truth recall against `NativeCxxBackend` AST/gate findings
  - Distinct rule categories covered (inline, ternary, comment, >80-line function, access section)
  - Canonical `RunTrace` JSONL emission (required for Harbor ATIF / GEPA / TRL)
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import time
from dataclasses import dataclass
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
CODEBOX_RIG = REPO_ROOT / "target" / "release" / "codebox-rig"
CODEBOX_AGY_RUN = Path(os.environ.get("TREEJEV_PLUGIN_CODEBOX", Path.home() / "Documents" / "GitHub" / "CodeBox")) / "bin" / "agy-run"
SEQUENCETREE_DIR = Path(os.environ.get("SEQUENCETREE_REPO", Path.home() / "Documents" / "GitHub" / "SequenceTree"))
REPORT_OUT = REPO_ROOT / "eval-train" / "artifacts" / "ab_latest.json"


def _load_dotenv() -> None:
    env_file = REPO_ROOT / ".env"
    if not env_file.is_file():
        return
    for line in env_file.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line or line.startswith("#") or "=" not in line:
            continue
        k, v = line.split("=", 1)
        os.environ.setdefault(k.strip(), v.strip().strip("'\""))


_load_dotenv()

TASKS = [
    {
        "id": "script-parser-audit",
        "file": "Source/Core/Script/ScriptParser.cpp",
        "prompt": (
            "Audit Source/Core/Script/ScriptParser.cpp in SequenceTree for design-rule violations "
            "(inline functions, ternary operators, code comments) and readability issues (>80-line functions). "
            "Cite exact `path:line` references with verbatim code snippets."
        ),
    },
    {
        "id": "traversal-logic-audit",
        "file": "Source/Core/Traversal/TraversalLogic.cpp",
        "prompt": (
            "Audit Source/Core/Traversal/TraversalLogic.cpp in SequenceTree for design-rule violations "
            "and functions exceeding 80 lines. Cite exact `path:line` references with verbatim code snippets."
        ),
    },
    {
        "id": "value-field-audit",
        "file": "Source/Editor/Paint/ValueField.cpp",
        "prompt": (
            "Audit Source/Editor/Paint/ValueField.cpp in SequenceTree for design-rule violations "
            "(inline, ternary, comments) and readability issues (>80-line functions). "
            "Cite exact `path:line` references with verbatim code snippets."
        ),
    },
]

CITATION_RE = re.compile(r"([A-Za-z0-9_./-]+\.(?:cpp|h)):(\d+)")
BACKTICK_RE = re.compile(r"`([^`\n]{4,120})`")

RULE_PATTERNS = {
    "inline": re.compile(r"\binline\b", re.IGNORECASE),
    "ternary": re.compile(r"\bternary\b|\?[^:\n]+:", re.IGNORECASE),
    "comment": re.compile(r"\bcomment", re.IGNORECASE),
    "long_function": re.compile(r"80|long\s+function|lines?\s*\(limit", re.IGNORECASE),
    "access_section": re.compile(r"reopen|public:|private:|protected:", re.IGNORECASE),
}


@dataclass
class TaskEval:
    task_id: str
    arm: str
    wall_sec: float
    output_chars: int
    est_output_tokens: int
    citations_total: int
    citations_valid_line: int
    citation_precision_pct: float
    quotes_checked: int
    quotes_verified_on_disk: int
    quote_accuracy_pct: float
    gt_findings_mentioned: int
    gt_findings_total: int
    rule_categories_hit: list[str]
    has_run_trace: bool
    trace_bytes: int
    exit_code: int
    note: str = ""


def get_native_ground_truth(target_rel: str) -> list[str]:
    proc = subprocess.run(
        [
            str(CODEBOX_RIG),
            "--project-dir",
            str(SEQUENCETREE_DIR),
            "gates",
            "--backend",
            "native-cxx",
        ],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        return []
    data = json.loads(proc.stdout)
    findings: list[str] = []
    for chk in data.get("checks", []):
        for line in chk.get("stdout", "").splitlines():
            if target_rel in line:
                findings.append(line.strip())
    return findings


def resolve_citation_path(raw_path: str, task_file: str) -> Path | None:
    candidate = Path(raw_path)
    if candidate.is_absolute() and candidate.is_file():
        return candidate
    rel = SEQUENCETREE_DIR / raw_path.lstrip("./")
    if rel.is_file():
        return rel
    if candidate.name == Path(task_file).name:
        fallback = SEQUENCETREE_DIR / task_file
        if fallback.is_file():
            return fallback
    return None


def grade_output(
    task_id: str,
    task_file: str,
    arm: str,
    text: str,
    wall_sec: float,
    exit_code: int,
    gt: list[str],
    trace_path: Path | None = None,
    note: str = "",
) -> TaskEval:
    matches = CITATION_RE.findall(text)
    file_lines_cache: dict[Path, list[str]] = {}
    valid_lines = 0
    for raw_file, line_str in matches:
        ln = int(line_str)
        full = resolve_citation_path(raw_file, task_file)
        if full is not None:
            if full not in file_lines_cache:
                file_lines_cache[full] = full.read_text(encoding="utf-8", errors="ignore").splitlines()
            if 1 <= ln <= len(file_lines_cache[full]):
                valid_lines += 1

    # Verify inline code quotes on lines that also carry a path:line citation
    quotes_checked = 0
    quotes_verified = 0
    target_full = SEQUENCETREE_DIR / task_file
    target_text = target_full.read_text(encoding="utf-8", errors="ignore") if target_full.is_file() else ""
    for out_line in text.splitlines():
        if not CITATION_RE.search(out_line):
            continue
        for snippet in BACKTICK_RE.findall(out_line):
            if CITATION_RE.fullmatch(snippet.strip()) or snippet.strip().endswith((".cpp", ".h")):
                continue
            quotes_checked += 1
            if snippet.strip() in target_text:
                quotes_verified += 1

    gt_hits = 0
    for g in gt:
        m = CITATION_RE.search(g)
        if m and f":{m.group(2)}" in text:
            gt_hits += 1

    categories = [name for name, pat in RULE_PATTERNS.items() if pat.search(text)]
    has_trace = bool(trace_path and trace_path.is_file() and trace_path.stat().st_size > 0)
    trace_bytes = trace_path.stat().st_size if has_trace and trace_path else 0

    chars = len(text.strip())
    est_tokens = max(0, round(chars / 4))
    cit_prec = round((valid_lines / len(matches)) * 100.0, 1) if matches else 0.0
    quote_acc = round((quotes_verified / quotes_checked) * 100.0, 1) if quotes_checked else 0.0

    return TaskEval(
        task_id=task_id,
        arm=arm,
        wall_sec=round(wall_sec, 2),
        output_chars=chars,
        est_output_tokens=est_tokens,
        citations_total=len(matches),
        citations_valid_line=valid_lines,
        citation_precision_pct=cit_prec,
        quotes_checked=quotes_checked,
        quotes_verified_on_disk=quotes_verified,
        quote_accuracy_pct=quote_acc,
        gt_findings_mentioned=gt_hits,
        gt_findings_total=len(gt),
        rule_categories_hit=categories,
        has_run_trace=has_trace,
        trace_bytes=trace_bytes,
        exit_code=exit_code,
        note=note,
    )


def invoke_model(runner: str, model: str, prompt: str, timeout: int) -> tuple[str, float, int, str]:
    t0 = time.perf_counter()
    if runner == "agy":
        agy_model = model or "Gemini 4 Hydrogen (Low)"
        cmd = [
            str(CODEBOX_AGY_RUN),
            agy_model,
            "Gemini 4 Hydrogen (Low)",
            "--dangerously-skip-permissions",
            "--disable-slash-commands",
            "--print-timeout",
            "0",
            "-p",
            prompt,
        ]
    else:
        cmd = ["gemini", "--approval-mode", "yolo", "--skip-trust", "-o", "text"]
        if model:
            cmd += ["-m", model]
        cmd += ["-p", prompt]
    try:
        proc = subprocess.run(
            cmd,
            cwd=SEQUENCETREE_DIR,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=timeout,
            check=False,
        )
        wall = time.perf_counter() - t0
        combined = (proc.stderr.strip() or proc.stdout.strip()).splitlines()
        err_tail = combined[-1] if combined else ""
        note = err_tail[:120] if proc.returncode != 0 else ""
        return proc.stdout + "\n" + proc.stderr, wall, proc.returncode, note
    except subprocess.TimeoutExpired:
        return "", time.perf_counter() - t0, 124, f"timeout>{timeout}s"


def run_with_codebox_rig(
    runner: str, model: str, task: dict[str, str], gt: list[str], timeout: int
) -> tuple[str, float, int, str, Path]:
    t0 = time.perf_counter()
    trace_path = Path(f"/tmp/codebox_ab_{task['id']}.jsonl")
    if trace_path.exists():
        trace_path.unlink()
    rig_proc = subprocess.run(
        [
            str(CODEBOX_RIG),
            "--project-dir",
            str(SEQUENCETREE_DIR),
            "-p",
            task["prompt"],
            "--json",
            "--trace-out",
            str(trace_path),
        ],
        capture_output=True,
        text=True,
        check=False,
    )
    ast_context = "\n".join(gt[:20]) if gt else "(No native-cxx gate violations found)"
    grounded_prompt = (
        f"[codebox-rig TurnProfile]\n{rig_proc.stdout.strip()}\n\n"
        f"[NativeCxxBackend AST & Gate Scan for {task['file']}]\n{ast_context}\n\n"
        f"Task: {task['prompt']}\n"
        "Use the verified AST scan above and cite exact path:line numbers with verbatim backticked code snippets. Do not modify files."
    )
    out, _, rc, note = invoke_model(runner, model, grounded_prompt, timeout)
    return out, time.perf_counter() - t0, rc, note, trace_path


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--runner", choices=["gemini", "agy"], default="gemini")
    parser.add_argument("--model", default="gemini-3.8-flash")
    parser.add_argument("--timeout", type=int, default=90)
    parser.add_argument("--limit", type=int, default=3)
    parser.add_argument("--dry-run", action="store_true")
    args = parser.parse_args()

    selected = TASKS[: max(1, args.limit)]
    results: list[TaskEval] = []

    for idx, task in enumerate(selected, start=1):
        gt = get_native_ground_truth(task["file"])
        if args.dry_run:
            t0 = time.perf_counter()
            trace_path = Path(f"/tmp/codebox_ab_{task['id']}.jsonl")
            rig_out = subprocess.run(
                [
                    str(CODEBOX_RIG),
                    "--project-dir",
                    str(SEQUENCETREE_DIR),
                    "-p",
                    task["prompt"],
                    "--json",
                    "--trace-out",
                    str(trace_path),
                ],
                capture_output=True,
                text=True,
                check=False,
            )
            wall = time.perf_counter() - t0
            synthetic = "\n".join(gt) + "\n" + rig_out.stdout
            results.append(
                grade_output(
                    task["id"], task["file"], "rust-dry-run", synthetic, wall, rig_out.returncode, gt, trace_path
                )
            )
            continue

        print(f"[{idx}/{len(selected)}] {task['id']} -> without_harness ({args.runner}:{args.model})...", flush=True)
        raw_out, raw_t, raw_rc, raw_note = invoke_model(args.runner, args.model, task["prompt"], args.timeout)
        r_raw = grade_output(task["id"], task["file"], "without_harness", raw_out, raw_t, raw_rc, gt, None, raw_note)
        results.append(r_raw)
        print(f"    done in {r_raw.wall_sec:.2f}s (exit={r_raw.exit_code}) {r_raw.note}", flush=True)

        print(f"[{idx}/{len(selected)}] {task['id']} -> with_codebox_rig ({args.runner}:{args.model})...", flush=True)
        rig_out, rig_t, rig_rc, rig_note, trace_path = run_with_codebox_rig(
            args.runner, args.model, task, gt, args.timeout
        )
        r_rig = grade_output(
            task["id"], task["file"], "with_codebox_rig", rig_out, rig_t, rig_rc, gt, trace_path, rig_note
        )
        results.append(r_rig)
        print(f"    done in {r_rig.wall_sec:.2f}s (exit={r_rig.exit_code}) {r_rig.note}", flush=True)

    REPORT_OUT.parent.mkdir(parents=True, exist_ok=True)
    REPORT_OUT.write_text(
        json.dumps([r.__dict__ for r in results], indent=2) + "\n", encoding="utf-8"
    )

    print("\n| Task | Arm | Wall (s) | ~Out Tok | Citations | Verbatim Quotes | GT Recall | Trace |")
    print("| :--- | :--- | ---: | ---: | ---: | ---: | ---: | :---: |")
    for r in results:
        print(
            f"| {r.task_id} | {r.arm} | {r.wall_sec:.2f} | {r.est_output_tokens} | "
            f"{r.citations_valid_line}/{r.citations_total} | "
            f"{r.quotes_verified_on_disk}/{r.quotes_checked} | "
            f"{r.gt_findings_mentioned}/{r.gt_findings_total} | "
            f"{'yes' if r.has_run_trace else 'no'} |"
        )
    print(f"\nSaved report to {REPORT_OUT}")


if __name__ == "__main__":
    main()
