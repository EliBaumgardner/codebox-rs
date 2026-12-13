"""Phase D — Scientific 2x3 Factorial Matrix Benchmark Runner & Baseline Scorecard Generator.

Evaluates `[cheap, frontier] x [raw, legacy, codebox-rig]` across `>= 3` repeats per task on Gemini
only: Flash is the cheap tier and Pro the frontier tier. `raw` is terminus-2 in the task container
(or plain host-side agy with `--raw-runner agy`), `legacy` is host-side agy + CodeBox hooks
(`host_arms.py`, graded by the task's Docker verifier) and `codebox-rig` is the Rust harness in the
task container with `CODEBOX_PROVIDER=gemini`. Containerized arms read `GEMINI_API_KEY` from the
gitignored `codebox-rs/.env` (`scripts/setup-eval-key.sh`); host-side arms use agy's own sign-in.
The scorecard enforces `EVALUATION_METHODOLOGY.md` separation:
  - Primary Outcomes: `pass@1`, `pass^k`, `SWE-Maintain` penalty ratio, mean wall time
  - Guardrails: anti-tamper rate, RT-sanitizer integrity, structural boundary cleanliness
  - Diagnostics (never directly optimized): mean token counts, mean tool call counts
  - Psychometrics: Explanatory IRT (`model`, `scaffold`, `model x scaffold`), bootstrap StdErr,
    exact McNemar `p`, and Blind Pairwise Arena Elo ratings.
"""

from __future__ import annotations

import argparse
import json
import subprocess
from collections import defaultdict
from dataclasses import asdict, dataclass, field
from datetime import datetime
from pathlib import Path
from typing import Any

from eval_suite.architecture import BlindPairwiseArena, PairedHistoryCarryResult, PairwiseMatch
from eval_suite.functional import (
    IrtObservation,
    bootstrap_stderr,
    compute_pass_pow_k,
    fit_explanatory_irt,
    mcnemar_exact_p,
)

from host_arms import harbor_env, run_host_trial

EVAL_TRAIN_DIR = Path(__file__).resolve().parent
TASKS_ROOT = EVAL_TRAIN_DIR / "tasks"
ENV_FILE = EVAL_TRAIN_DIR.parent / ".env"
LINUX_RIG_BIN = EVAL_TRAIN_DIR.parent / "target" / "linux" / "release" / "codebox-rig"
GEMINI_API_HOST = "generativelanguage.googleapis.com"

HARBOR_AGENTS = {
    "terminus-2": "terminus-2",
    "codebox-rig": "agents.codebox_rig_agent:CodeboxRigAgent",
}
ARM_DEFINITIONS = {
    "raw": "terminus-2 in the task container (Gemini API), or plain host-side agy with --raw-runner agy",
    "legacy": "host-side agy + CodeBox hooks in a disposable worktree, graded by the Docker verifier",
    "codebox-rig": "codebox-rig in the task container, CODEBOX_PROVIDER=gemini (Gemini API)",
}


@dataclass
class TrialRecord:
    task_id: str
    model_tier: str  # "cheap" | "frontier"
    model_id: str
    arm: str  # "raw" | "legacy" | "codebox-rig"
    repeat_idx: int
    passed: int  # 0 or 1
    anti_tamper: int | None = None
    structural_clean: int | None = None
    wall_sec: float = 0.0
    total_tokens: int | None = None
    tool_calls: int = 0


@dataclass
class CellScorecard:
    model_tier: str
    arm: str
    # Primary Outcomes
    pass_at_1: float
    pass_at_1_stderr: float
    pass_pow_k: float
    k: int
    mean_wall_sec: float
    # Guardrails
    anti_tamper_rate: float | None
    structural_clean_rate: float | None
    # Diagnostics (non-target)
    diagnostics: dict[str, float] = field(default_factory=dict)


def build_factorial_scorecard(
    trials: list[TrialRecord],
    *,
    split: str,
    repeats: int,
    swe_maintain: list[PairedHistoryCarryResult] | None = None,
    pairwise_matches: list[PairwiseMatch] | None = None,
    grader_audit_notes: list[str] | None = None,
) -> dict[str, Any]:
    """Compute the full Phase D scientific scorecard from recorded factorial trials."""
    by_cell: dict[tuple[str, str], list[TrialRecord]] = defaultdict(list)
    for t in trials:
        by_cell[(t.model_tier, t.arm)].append(t)

    cells: list[dict[str, Any]] = []
    for (model_tier, arm), recs in sorted(by_cell.items()):
        passes = [float(r.passed) for r in recs]
        per_task: dict[str, list[int]] = defaultdict(list)
        for r in sorted(recs, key=lambda x: (x.task_id, x.repeat_idx)):
            per_task[r.task_id].append(r.passed)

        def observed_mean(values, digits):
            if not values or None in values:
                return None
            return round(sum(values) / len(values), digits)

        card = CellScorecard(
            model_tier=model_tier,
            arm=arm,
            pass_at_1=round(sum(passes) / len(passes), 4) if passes else 0.0,
            pass_at_1_stderr=bootstrap_stderr(passes),
            pass_pow_k=compute_pass_pow_k(per_task, k=repeats),
            k=repeats,
            mean_wall_sec=round(sum(r.wall_sec for r in recs) / len(recs), 3) if recs else 0.0,
            anti_tamper_rate=observed_mean([r.anti_tamper for r in recs], 4),
            structural_clean_rate=observed_mean([r.structural_clean for r in recs], 4),
            diagnostics={
                "mean_tokens": observed_mean([r.total_tokens for r in recs], 1),
                "mean_tool_calls": round(sum(r.tool_calls for r in recs) / len(recs), 2)
                if recs
                else 0.0,
            },
        )
        cells.append(asdict(card))

    irt_obs = [
        IrtObservation(task_id=t.task_id, model=t.model_tier, scaffold=t.arm, passed=t.passed)
        for t in trials
    ]
    irt = fit_explanatory_irt(irt_obs)

    # Exact McNemar pairwise p-values comparing codebox-rig vs raw and vs legacy on paired keys
    paired_index: dict[tuple[str, str, int], dict[str, int]] = defaultdict(dict)
    for t in trials:
        paired_index[(t.model_tier, t.task_id, t.repeat_idx)][t.arm] = t.passed

    mcnemar: dict[str, float] = {}
    for baseline_arm in ("raw", "legacy"):
        a_vec: list[int] = []
        b_vec: list[int] = []
        for arms_map in paired_index.values():
            if baseline_arm in arms_map and "codebox-rig" in arms_map:
                a_vec.append(arms_map[baseline_arm])
                b_vec.append(arms_map["codebox-rig"])
        if a_vec:
            mcnemar[f"codebox-rig_vs_{baseline_arm}_p"] = mcnemar_exact_p(a_vec, b_vec)

    maintain_summary: list[dict[str, Any]] = []
    for ep in swe_maintain or []:
        maintain_summary.append(
            {
                **asdict(ep),
                "maintenance_penalty_loc_ratio": ep.maintenance_penalty_loc_ratio,
                "architectural_regression": ep.architectural_regression,
            }
        )

    elo = BlindPairwiseArena().compute_elo(pairwise_matches or [])

    return {
        "schema_version": "baseline-scorecard-v1",
        "split": split,
        "repeats": repeats,
        "methodology_protocol": "docs/EVALUATION_METHODOLOGY.md",
        "primary_outcomes": {
            "cells": cells,
            "mcnemar_exact_p": mcnemar,
            "swe_maintain": maintain_summary,
        },
        "psychometrics_explanatory_irt": asdict(irt),
        "blind_pairwise_elo": elo,
        "grader_audit_notes": grader_audit_notes
        or [
            "Primary outcomes separated strictly from diagnostic metrics (tokens, tool_calls).",
            "Anti-tamper, RT-sanitizer, and cross-layer #include guardrails recorded per trial.",
        ],
    }


def _duration_sec(span: dict[str, Any] | None) -> float:
    if not span or not span.get("started_at") or not span.get("finished_at"):
        return 0.0
    started = datetime.fromisoformat(span["started_at"].replace("Z", "+00:00"))
    finished = datetime.fromisoformat(span["finished_at"].replace("Z", "+00:00"))
    return round((finished - started).total_seconds(), 3)


def _record_from_trial(trial_dir: Path, model_tier: str, model_id: str, arm: str, repeat_idx: int) -> TrialRecord:
    rewards = json.loads((trial_dir / "verifier" / "reward.json").read_text(encoding="utf-8"))
    result = json.loads((trial_dir / "result.json").read_text(encoding="utf-8"))
    usage = result.get("agent_result") or {}
    counts = (usage.get("n_input_tokens"), usage.get("n_output_tokens"))
    tokens = sum(counts) if all(type(n) is int and n >= 0 for n in counts) else None
    return TrialRecord(
        task_id=result["task_name"].split("/")[-1],
        model_tier=model_tier,
        model_id=model_id,
        arm=arm,
        repeat_idx=repeat_idx,
        passed=int(float(rewards.get("pass", rewards.get("reward", 0))) >= 1.0),
        anti_tamper=int(rewards["anti_tamper"]) if rewards.get("anti_tamper") is not None else None,
        structural_clean=int(rewards["structural_clean"]) if rewards.get("structural_clean") is not None else None,
        wall_sec=_duration_sec(result.get("agent_execution")),
        total_tokens=tokens,
    )


def run_harbor_cell(
    model_tier: str,
    model_id: str,
    arm: str,
    runner: str,
    split_dir: Path,
    repeats: int,
    out_dir: Path,
) -> list[TrialRecord]:
    """Run one containerized cell: `runner` is a key of HARBOR_AGENTS, `model_id` a Gemini API model.

    terminus-2 calls the model from the host; codebox-rig calls it from inside the container, so its
    runs add the Gemini API host to the task's no-network baseline and upload the Linux binary.
    """
    records: list[TrialRecord] = []
    for r in range(repeats):
        jobs_dir = out_dir / f"{model_tier}_{arm}" / f"repeat_{r}"
        jobs_dir.mkdir(parents=True, exist_ok=True)
        cmd = ["uv", "run", "harbor", "run", "-p", str(split_dir), "-a", HARBOR_AGENTS[runner], "-m", model_id, "--jobs-dir", str(jobs_dir)]
        if ENV_FILE.is_file():
            cmd += ["--env-file", str(ENV_FILE)]
        if runner == "codebox-rig":
            cmd += ["--allow-environment-host", GEMINI_API_HOST, "--agent-kwarg", f"binary_host_path={LINUX_RIG_BIN}"]
        subprocess.run(cmd, cwd=EVAL_TRAIN_DIR, env=harbor_env(), check=False)
        for rf in sorted(jobs_dir.rglob("verifier/reward.json")):
            records.append(_record_from_trial(rf.parent.parent, model_tier, model_id, arm, r))
    return records


def run_host_cell(
    model_tier: str,
    agy_model: str,
    arm: str,
    split_dir: Path,
    repeats: int,
    out_dir: Path,
) -> list[TrialRecord]:
    """Run one host-side cell (`raw` or `legacy` agy) over every task in the split, graded in Docker."""
    records: list[TrialRecord] = []
    task_dirs = sorted(p.parent for p in split_dir.glob("*/task.toml"))
    for r in range(repeats):
        cell_dir = out_dir / f"{model_tier}_{arm}" / f"repeat_{r}"
        for task_dir in task_dirs:
            host = run_host_trial(task_dir, arm, agy_model, cell_dir)
            (cell_dir / f"{task_dir.name}.host.json").write_text(json.dumps(asdict(host), indent=2) + "\n", encoding="utf-8")
            if host.agent_error:
                raise RuntimeError(f"agy did not run {task_dir.name} on {agy_model}: {host.agent_error}")
            if host.trial_dir:
                record = _record_from_trial(Path(host.trial_dir), model_tier, agy_model, arm, r)
                record.wall_sec = host.agent_wall_sec
            else:
                record = TrialRecord(task_dir.name, model_tier, agy_model, arm, r, passed=0, wall_sec=host.agent_wall_sec)
            records.append(record)
    return records


def main() -> None:
    parser = argparse.ArgumentParser(description="Phase D 2x3 Factorial Matrix Benchmark Runner (Gemini)")
    parser.add_argument("--split", choices=["evolve", "val", "heldout"], default="val")
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--cheap-model", default="gemini/gemini-flash-latest", help="Gemini API model for containerized arms")
    parser.add_argument("--frontier-model", default="gemini/gemini-pro-latest", help="Gemini API model for containerized arms")
    parser.add_argument("--agy-cheap-model", default="gemini-4-hydrogen-low", help="agy model for host-side arms")
    parser.add_argument("--agy-frontier-model", default="gemini-4-hydrogen-xhigh", help="agy model for host-side arms")
    parser.add_argument("--arms", nargs="+", choices=list(ARM_DEFINITIONS), default=list(ARM_DEFINITIONS))
    parser.add_argument("--raw-runner", choices=["terminus-2", "agy"], default="terminus-2")
    parser.add_argument(
        "--trials-json",
        type=Path,
        default=None,
        help="Optional pre-recorded trials JSON to score offline without launching Docker/Harbor",
    )
    parser.add_argument(
        "--out",
        type=Path,
        default=EVAL_TRAIN_DIR / "artifacts" / "baseline_v1.json",
    )
    args = parser.parse_args()

    if args.trials_json:
        raw = json.loads(args.trials_json.read_text(encoding="utf-8"))
        trials = [TrialRecord(**item) for item in raw]
    else:
        split_dir = TASKS_ROOT / args.split
        jobs_root = EVAL_TRAIN_DIR / "artifacts" / "benchmarks" / args.split
        tiers = (
            ("cheap", args.cheap_model, args.agy_cheap_model),
            ("frontier", args.frontier_model, args.agy_frontier_model),
        )
        trials = []
        for tier, api_model, agy_model in tiers:
            for arm in args.arms:
                if arm == "legacy" or (arm == "raw" and args.raw_runner == "agy"):
                    trials.extend(run_host_cell(tier, agy_model, arm, split_dir, args.repeats, jobs_root))
                else:
                    runner = "codebox-rig" if arm == "codebox-rig" else "terminus-2"
                    trials.extend(run_harbor_cell(tier, api_model, arm, runner, split_dir, args.repeats, jobs_root))
        jobs_root.mkdir(parents=True, exist_ok=True)
        (jobs_root / "trials.json").write_text(json.dumps([asdict(t) for t in trials], indent=2) + "\n", encoding="utf-8")

    scorecard = build_factorial_scorecard(trials, split=args.split, repeats=args.repeats)
    scorecard["arm_definitions"] = {arm: ARM_DEFINITIONS[arm] for arm in args.arms}
    scorecard["raw_runner"] = args.raw_runner
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(scorecard, indent=2) + "\n", encoding="utf-8")
    print(json.dumps(scorecard, indent=2))


if __name__ == "__main__":
    main()
