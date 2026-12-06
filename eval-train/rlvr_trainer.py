"""Phase E2 — Frozen-Milestone Loop 4 RLVR Trainer Wrapper (TRL + OpenEnv + Harbor).

Strictly enforces two safety invariants from `EVALUATION_IMPLEMENTATION_PLAN.md`:
  1. Only runs against a tagged frozen harness milestone (`codebox-rig@vX.Y`).
  2. Gates all secondary shaping rewards (tool discipline, structural cleanliness, efficiency)
     strictly on `R_pass == 1.0` so RL cannot reward-hack partial tests.
"""

from __future__ import annotations

import argparse
import json
import re
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any

FROZEN_TAG_RE = re.compile(r"^codebox-rig@v\d+\.\d+(?:\.\d+)?$")


@dataclass(frozen=True)
class RlvrRewardInput:
    r_pass: float  # 0.0 or 1.0
    anti_tamper: bool
    structural_clean: bool
    realtime_sanitizer_clean: bool
    efficiency_bonus: float  # [0.0, 0.2]


def compute_gated_rlvr_reward(inp: RlvrRewardInput) -> float:
    """Compute scalar RLVR reward gated strictly on `R_pass == 1.0`."""
    if inp.r_pass < 1.0 or not inp.anti_tamper:
        return 0.0
    shaping = 0.0
    if inp.structural_clean:
        shaping += 0.1
    if inp.realtime_sanitizer_clean:
        shaping += 0.1
    shaping += max(0.0, min(0.2, inp.efficiency_bonus))
    return round(1.0 + shaping, 4)


@dataclass(frozen=True)
class FrozenMilestoneRlvrConfig:
    milestone_tag: str
    base_model: str
    frozen_binary_path: str
    harbor_evolve_dir: str
    output_adapter_dir: str
    lora_rank: int = 16
    group_size: int = 4
    learning_rate: float = 5e-6

    def validate(self) -> None:
        if not FROZEN_TAG_RE.match(self.milestone_tag):
            raise ValueError(
                f"RLVR requires a frozen tagged milestone `codebox-rig@vX.Y`, got `{self.milestone_tag}`"
            )


def build_trl_launch_plan(cfg: FrozenMilestoneRlvrConfig) -> dict[str, Any]:
    cfg.validate()
    return {
        "trainer": "trl.HarnessAsyncGRPOTrainer",
        "environment": "openenv.HarborEnvironment",
        "milestone_tag": cfg.milestone_tag,
        "frozen_binary_path": cfg.frozen_binary_path,
        "reward_gate": "R_pass == 1.0 strictly gates all secondary shaping rewards",
        "config": asdict(cfg),
    }


def main() -> None:
    parser = argparse.ArgumentParser(description="Validate and emit a Frozen-Milestone RLVR plan")
    parser.add_argument("--milestone-tag", required=True, help="e.g. codebox-rig@v0.1")
    parser.add_argument("--base-model", default="Qwen/Qwen2.5-Coder-7B-Instruct")
    parser.add_argument("--binary", default="target/release/codebox-rig")
    parser.add_argument("--evolve-dir", default="eval-train/tasks/evolve")
    parser.add_argument("--out-dir", default="eval-train/artifacts/rlvr_lora")
    args = parser.parse_args()

    cfg = FrozenMilestoneRlvrConfig(
        milestone_tag=args.milestone_tag,
        base_model=args.base_model,
        frozen_binary_path=args.binary,
        harbor_evolve_dir=args.evolve_dir,
        output_adapter_dir=args.out_dir,
    )
    print(json.dumps(build_trl_launch_plan(cfg), indent=2))


if __name__ == "__main__":
    main()
