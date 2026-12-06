"""GEPA Pareto optimization over `TurnProfile` + `inquiry` / `analyst` prompts.

Uses `tasks/evolve/` for reflective mutations and `tasks/val/` for Pareto frontier selection.
`tasks/heldout/` is intentionally never touched by this script.
"""

from __future__ import annotations

import json
import subprocess
import tempfile
from dataclasses import dataclass
from pathlib import Path
from typing import Any

import gepa
from gepa.core.adapter import EvaluationBatch, GEPAAdapter

EVAL_TRAIN_DIR = Path(__file__).resolve().parent
EVOLVE_DIR = EVAL_TRAIN_DIR / "tasks" / "evolve"
VAL_DIR = EVAL_TRAIN_DIR / "tasks" / "val"
OUT_DIR = EVAL_TRAIN_DIR / "artifacts" / "gepa"


@dataclass(frozen=True)
class HarborTaskInst:
    task_id: str
    task_dir: Path


@dataclass
class HarborTrace:
    task_id: str
    reward: dict[str, float]
    trajectory_excerpt: str
    stderr: str


class CodeboxHarborAdapter(GEPAAdapter[HarborTaskInst, HarborTrace, dict[str, Any]]):
    def __init__(self, model: str) -> None:
        self.model = model

    def _run_single_task(
        self, inst: HarborTaskInst, candidate_dir: Path, jobs_dir: Path
    ) -> tuple[dict[str, Any], float, dict[str, float], HarborTrace]:
        cmd = [
            "harbor",
            "run",
            "-p",
            str(inst.task_dir),
            "-a",
            "agents.codebox_rig_agent:CodeboxRigAgent",
            "-m",
            self.model,
            "--jobs-dir",
            str(jobs_dir),
            "--ak",
            f"turn_profile_path={candidate_dir / 'turn_profile.toml'}",
            "--ak",
            f"inquiry_prompt_path={candidate_dir / 'inquiry_prompt.md'}",
            "--ak",
            f"analyst_prompt_path={candidate_dir / 'analyst_prompt.md'}",
        ]
        proc = subprocess.run(cmd, capture_output=True, text=True, check=False)

        reward_files = sorted(jobs_dir.rglob("reward.json"))
        traj_files = sorted(jobs_dir.rglob("trajectory.json"))

        reward_map: dict[str, float] = {"pass": 0.0}
        if reward_files:
            raw = json.loads(reward_files[-1].read_text(encoding="utf-8"))
            reward_map = {k: float(v) for k, v in raw.items() if isinstance(v, (int, float))}

        traj_excerpt = ""
        step_count = 0
        if traj_files:
            traj_data = json.loads(traj_files[-1].read_text(encoding="utf-8"))
            steps = traj_data.get("steps", [])
            step_count = len(steps)
            traj_excerpt = json.dumps(steps[-6:], indent=2)[:4000]

        pass_score = reward_map.get("pass", reward_map.get("reward", 0.0))
        efficiency = max(0.0, 1.0 - (step_count / 40.0))
        objectives = {"pass": pass_score, "efficiency": efficiency}

        trace = HarborTrace(
            task_id=inst.task_id,
            reward=reward_map,
            trajectory_excerpt=traj_excerpt,
            stderr=proc.stderr[-2000:],
        )
        return reward_map, pass_score, objectives, trace

    def evaluate(
        self,
        batch: list[HarborTaskInst],
        candidate: dict[str, str],
        capture_traces: bool = False,
    ) -> EvaluationBatch[HarborTrace, dict[str, Any]]:
        outputs: list[dict[str, Any]] = []
        scores: list[float] = []
        objective_scores: list[dict[str, float]] = []
        trajectories: list[HarborTrace] | None = [] if capture_traces else None

        with tempfile.TemporaryDirectory(prefix="gepa_codebox_") as tmp:
            tmp_path = Path(tmp)
            cand_dir = tmp_path / "candidate"
            cand_dir.mkdir()
            (cand_dir / "turn_profile.toml").write_text(candidate["turn_profile_toml"], "utf-8")
            (cand_dir / "inquiry_prompt.md").write_text(candidate["inquiry_prompt"], "utf-8")
            (cand_dir / "analyst_prompt.md").write_text(candidate["analyst_prompt"], "utf-8")

            for inst in batch:
                jobs_dir = tmp_path / "jobs" / inst.task_id
                jobs_dir.mkdir(parents=True, exist_ok=True)
                out, score, objs, trace = self._run_single_task(inst, cand_dir, jobs_dir)
                outputs.append(out)
                scores.append(score)
                objective_scores.append(objs)
                if trajectories is not None:
                    trajectories.append(trace)

        return EvaluationBatch(
            outputs=outputs,
            scores=scores,
            trajectories=trajectories,
            objective_scores=objective_scores,
        )

    def make_reflective_dataset(
        self,
        candidate: dict[str, str],
        eval_batch: EvaluationBatch[HarborTrace, dict[str, Any]],
        components_to_update: list[str],
    ) -> dict[str, list[dict[str, Any]]]:
        reflective: dict[str, list[dict[str, Any]]] = {comp: [] for comp in components_to_update}
        for trace, score in zip(eval_batch.trajectories or [], eval_batch.scores, strict=True):
            record = {
                "Inputs": {"task_id": trace.task_id},
                "Generated Outputs": {"trajectory_tail": trace.trajectory_excerpt},
                "Feedback": (
                    f"score={score:.3f}; verifier={json.dumps(trace.reward)}; "
                    f"stderr_tail={trace.stderr}"
                ),
            }
            for comp in components_to_update:
                reflective[comp].append(record)
        return reflective


def load_split(split_dir: Path) -> list[HarborTaskInst]:
    return [
        HarborTaskInst(task_id=p.name, task_dir=p)
        for p in sorted(split_dir.iterdir())
        if p.is_dir() and (p / "task.toml").is_file()
    ]


def main() -> None:
    seed_candidate = {
        "turn_profile_toml": (
            "max_turns = 24\n"
            "read_only_inquiry_turns = 4\n"
            "ratchet_write_after_plan = true\n"
        ),
        "inquiry_prompt": (
            "Inspect target C++20 symbols, headers, and CMake/Catch2 targets read-only. "
            "Emit a structured InquiryResult citing exact file paths and line numbers."
        ),
        "analyst_prompt": (
            "Synthesize an AnalysisResult with root cause, minimal diff scope, and "
            "real-time safety invariants before proposing edits."
        ),
    }

    trainset = load_split(EVOLVE_DIR)
    valset = load_split(VAL_DIR)
    adapter = CodeboxHarborAdapter(model="openai/gpt-5-mini")

    result = gepa.optimize(
        seed_candidate=seed_candidate,
        trainset=trainset,
        valset=valset,
        adapter=adapter,
        reflection_lm="anthropic/claude-sonnet-4-6",
        max_metric_calls=40,
    )

    OUT_DIR.mkdir(parents=True, exist_ok=True)
    (OUT_DIR / "best_candidate.json").write_text(
        json.dumps(result.best_candidate, indent=2) + "\n",
        encoding="utf-8",
    )
    print(f"Saved best GEPA candidate to {OUT_DIR / 'best_candidate.json'}")


if __name__ == "__main__":
    main()
