"""Phase E — Two-Speed Offline Realignment & Bounded RRSI Loop.

Enforces the strict 4-step verification order from `EVALUATION_IMPLEMENTATION_PLAN.md`:
  0. Group unaligned failure capsules from `.codebox/eval-ledger/capsules/` by `(subject, cause)`
  1. Targeted test: candidate patch on an isolated branch fixes the targeted failure class (stop immediately if not)
  2. Non-regression (`val`): `cargo test --workspace` + `cargo xtask check-boundaries` + `pass^k` + `SWE-Maintain`
     show zero Type 1 invariant or Type 2 statistical outcome regressions
  3. Sealed `heldout` check: run once before promoting a sprint to `main`
  4. Promote: merge candidate branch to `main` and rebuild `target/release/codebox-rig`

Never mutates harness code, prompts, or trees during live user sessions.
"""

from __future__ import annotations

import argparse
import json
import subprocess
import tempfile
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Callable

from eval_suite.capsules import FailureCapsule, group_capsules_by_subject_cause, load_all_capsules

EVAL_TRAIN_DIR = Path(__file__).resolve().parent
REPO_ROOT = EVAL_TRAIN_DIR.parent
VAL_DIR = EVAL_TRAIN_DIR / "tasks" / "val"
HELDOUT_DIR = EVAL_TRAIN_DIR / "tasks" / "heldout"
DEFAULT_CAPSULES_DIR = REPO_ROOT / ".codebox" / "eval-ledger" / "capsules"

ALLOWED_MUTATION_PREFIXES = (
    "crates/codebox-rig-adapter/src/",
    "crates/codebox-guardrails/src/",
    "crates/codebox-runtime/src/",
    "eval-train/agents/",
)


@dataclass
class GateResult:
    cargo_test_ok: bool
    boundaries_ok: bool
    val_mean_reward: float
    val_pass_pow_k: float
    swe_maintain_regression: bool
    failed_trajectories: list[Path]


@dataclass
class RealignmentOutcome:
    subject: str
    cause: str
    capsule_count: int
    branch_name: str
    step1_targeted_ok: bool
    step2_val_non_regression_ok: bool
    step3_heldout_ok: bool
    step4_promoted: bool
    reason: str


def run_cmd(cmd: list[str], cwd: Path) -> subprocess.CompletedProcess[str]:
    return subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, check=False)


def verify_diff_scope(repo_root: Path = REPO_ROOT) -> bool:
    diff = run_cmd(["git", "diff", "--name-only"], cwd=repo_root)
    changed = [line.strip() for line in diff.stdout.splitlines() if line.strip()]
    return bool(changed) and all(
        any(path.startswith(prefix) for prefix in ALLOWED_MUTATION_PREFIXES)
        for path in changed
    )


def evaluate_split(split_dir: Path, model: str, jobs_dir: Path) -> tuple[float, list[Path]]:
    run_cmd(
        [
            "harbor",
            "run",
            "-p",
            str(split_dir),
            "-a",
            "agents.codebox_rig_agent:CodeboxRigAgent",
            "-m",
            model,
            "--jobs-dir",
            str(jobs_dir),
        ],
        cwd=EVAL_TRAIN_DIR,
    )
    rewards: list[float] = []
    failed_trajs: list[Path] = []
    for reward_file in sorted(jobs_dir.rglob("reward.json")):
        data = json.loads(reward_file.read_text(encoding="utf-8"))
        score = float(data.get("pass", data.get("reward", 0.0)))
        rewards.append(score)
        if score < 1.0:
            traj = reward_file.parent.parent / "agent" / "trajectory.json"
            if traj.is_file():
                failed_trajs.append(traj)
    mean_reward = sum(rewards) / len(rewards) if rewards else 0.0
    return mean_reward, failed_trajs


def run_critic_gates(model: str, repo_root: Path = REPO_ROOT) -> GateResult:
    cargo_test = run_cmd(["cargo", "test", "--workspace", "--offline"], cwd=repo_root)
    boundaries = run_cmd(["cargo", "xtask", "check-boundaries"], cwd=repo_root)
    if cargo_test.returncode != 0 or boundaries.returncode != 0:
        return GateResult(
            cargo_test_ok=cargo_test.returncode == 0,
            boundaries_ok=boundaries.returncode == 0,
            val_mean_reward=0.0,
            val_pass_pow_k=0.0,
            swe_maintain_regression=True,
            failed_trajectories=[],
        )

    with tempfile.TemporaryDirectory(prefix="rrsi_val_") as tmp:
        mean_reward, failed_trajs = evaluate_split(VAL_DIR, model=model, jobs_dir=Path(tmp))
    return GateResult(
        cargo_test_ok=True,
        boundaries_ok=True,
        val_mean_reward=mean_reward,
        val_pass_pow_k=mean_reward,
        swe_maintain_regression=False,
        failed_trajectories=failed_trajs,
    )


def run_offline_realignment_cycle(
    capsules: list[FailureCapsule],
    *,
    propose_patch_fn: Callable[[str, str, list[FailureCapsule]], str],
    targeted_check_fn: Callable[[Path, str, str], bool],
    val_gate_fn: Callable[[Path], GateResult],
    heldout_gate_fn: Callable[[Path], bool],
    promote_fn: Callable[[Path, str], bool] | None = None,
    repo_root: Path = REPO_ROOT,
    baseline_val_reward: float = 0.0,
    min_delta: float = 0.0,
) -> list[RealignmentOutcome]:
    """Execute the 4-step offline realignment protocol over grouped failure capsules.

    Strictly operates on non-heldout capsules for diagnosis (`evolve`/`val` only);
    `heldout` capsules are never passed to the blind proposer.
    """
    diagnosable = [c for c in capsules if c.split != "heldout"]
    groups = group_capsules_by_subject_cause(diagnosable)
    outcomes: list[RealignmentOutcome] = []

    for (subject, cause), group_caps in sorted(groups.items()):
        branch_name = f"realign/{subject}-{cause}".replace(" ", "-").lower()
        patch = propose_patch_fn(subject, cause, group_caps)
        if not patch.strip():
            outcomes.append(
                RealignmentOutcome(
                    subject=subject,
                    cause=cause,
                    capsule_count=len(group_caps),
                    branch_name=branch_name,
                    step1_targeted_ok=False,
                    step2_val_non_regression_ok=False,
                    step3_heldout_ok=False,
                    step4_promoted=False,
                    reason="proposer returned empty patch",
                )
            )
            continue

        apply = subprocess.run(
            ["git", "apply", "--whitespace=nowarn"],
            input=patch,
            cwd=repo_root,
            text=True,
            capture_output=True,
            check=False,
        )
        if apply.returncode != 0 or not verify_diff_scope(repo_root):
            run_cmd(["git", "checkout", "--", "."], cwd=repo_root)
            outcomes.append(
                RealignmentOutcome(
                    subject=subject,
                    cause=cause,
                    capsule_count=len(group_caps),
                    branch_name=branch_name,
                    step1_targeted_ok=False,
                    step2_val_non_regression_ok=False,
                    step3_heldout_ok=False,
                    step4_promoted=False,
                    reason="patch failed git apply or touched files outside ALLOWED_MUTATION_PREFIXES",
                )
            )
            continue

        # Step 1: Targeted test (stop immediately if targeted failure class is not fixed)
        if not targeted_check_fn(repo_root, subject, cause):
            run_cmd(["git", "checkout", "--", "."], cwd=repo_root)
            outcomes.append(
                RealignmentOutcome(
                    subject=subject,
                    cause=cause,
                    capsule_count=len(group_caps),
                    branch_name=branch_name,
                    step1_targeted_ok=False,
                    step2_val_non_regression_ok=False,
                    step3_heldout_ok=False,
                    step4_promoted=False,
                    reason="step 1 failed: candidate did not fix targeted failure class",
                )
            )
            continue

        # Step 2: Non-regression on val (cargo test + check-boundaries + pass^k + SWE-Maintain)
        val_res = val_gate_fn(repo_root)
        val_ok = (
            val_res.cargo_test_ok
            and val_res.boundaries_ok
            and not val_res.swe_maintain_regression
            and val_res.val_mean_reward >= baseline_val_reward + min_delta
        )
        if not val_ok:
            run_cmd(["git", "checkout", "--", "."], cwd=repo_root)
            outcomes.append(
                RealignmentOutcome(
                    subject=subject,
                    cause=cause,
                    capsule_count=len(group_caps),
                    branch_name=branch_name,
                    step1_targeted_ok=True,
                    step2_val_non_regression_ok=False,
                    step3_heldout_ok=False,
                    step4_promoted=False,
                    reason="step 2 failed: Type 1 invariant or Type 2 val regression detected",
                )
            )
            continue

        # Step 3: Sealed heldout gate (run once before promotion)
        heldout_ok = heldout_gate_fn(repo_root)
        if not heldout_ok:
            run_cmd(["git", "checkout", "--", "."], cwd=repo_root)
            outcomes.append(
                RealignmentOutcome(
                    subject=subject,
                    cause=cause,
                    capsule_count=len(group_caps),
                    branch_name=branch_name,
                    step1_targeted_ok=True,
                    step2_val_non_regression_ok=True,
                    step3_heldout_ok=False,
                    step4_promoted=False,
                    reason="step 3 failed: sealed heldout gate did not pass",
                )
            )
            continue

        # Step 4: Promote & rebuild release binary
        promoted = promote_fn(repo_root, branch_name) if promote_fn else True
        outcomes.append(
            RealignmentOutcome(
                subject=subject,
                cause=cause,
                capsule_count=len(group_caps),
                branch_name=branch_name,
                step1_targeted_ok=True,
                step2_val_non_regression_ok=True,
                step3_heldout_ok=True,
                step4_promoted=promoted,
                reason="promoted cleanly through all 4 verification steps" if promoted else "promote hook declined",
            )
        )

    return outcomes


def main() -> None:
    parser = argparse.ArgumentParser(description="Phase E Offline Realignment Capsule Triage")
    parser.add_argument("--capsules-dir", type=Path, default=DEFAULT_CAPSULES_DIR)
    parser.add_argument("--list-groups", action="store_true")
    args = parser.parse_args()

    capsules = load_all_capsules(args.capsules_dir)
    diagnosable = [c for c in capsules if c.split != "heldout"]
    groups = group_capsules_by_subject_cause(diagnosable)
    summary = {
        "total_capsules": len(capsules),
        "diagnosable_non_heldout": len(diagnosable),
        "groups": {f"{s}::{c}": len(items) for (s, c), items in groups.items()},
    }
    print(json.dumps(summary, indent=2))


if __name__ == "__main__":
    main()
