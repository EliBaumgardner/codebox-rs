"""Level 3 — Architectural Quality, Maintenance Debt & Behavioral Oracle Evaluation.

Implements:
  1. `StructuralDiffAnalyzer`: deterministic cross-layer `#include` boundary violation & diff
     footprint analyzer.
  2. `PairedHistoryCarrySpec` + `PairedHistoryCarryResult`: SWE-Maintain (arXiv:2610.14768) paired
     protocol running Task T_k from both human-developer history (control) and agent history
     (treatment) to objectively quantify architectural debt.
  3. `MutationOracleSummary`: tracks C++ mutation score (`MS = |K|/|V|`), `KillComplete@1`, and
     `-fsanitize=realtime` pass status (arXiv:2611.21797, arXiv:2610.36584).
  4. `BlindPairwiseArena`: anonymized X/Y diff packets + Elo ratings for passing designs.
"""

from __future__ import annotations

import json
import math
import random
import re
from dataclasses import asdict, dataclass, field
from pathlib import Path

INCLUDE_RE = re.compile(r'^\+\s*#\s*include\s+[<"]([^>"]+)[>"]')
DIFF_FILE_RE = re.compile(r"^\+\+\+\s+b/(.+)$")

DEFAULT_FORBIDDEN_LAYER_EDGES: list[tuple[str, str]] = [
    ("Source/Core/", "Processor/"),
    ("Source/Core/", "Editor/"),
    ("Source/Processor/Playback/", "Editor/"),
    ("Source/Processor/Channels/", "Editor/"),
]


@dataclass
class StructuralMetrics:
    files_touched: int
    lines_added: int
    lines_removed: int
    net_loc_delta: int
    new_includes: int
    layer_boundary_violations: list[str] = field(default_factory=list)


class StructuralDiffAnalyzer:
    """Deterministic static analyzer over unified git diffs."""

    def __init__(self, forbidden_edges: list[tuple[str, str]] | None = None) -> None:
        self.forbidden_edges = (
            forbidden_edges if forbidden_edges is not None else DEFAULT_FORBIDDEN_LAYER_EDGES
        )

    def analyze_diff(self, diff_text: str) -> StructuralMetrics:
        files: set[str] = set()
        current_file = ""
        added = 0
        removed = 0
        new_includes = 0
        violations: list[str] = []

        for line in diff_text.splitlines():
            m_file = DIFF_FILE_RE.match(line)
            if m_file:
                current_file = m_file.group(1).strip()
                files.add(current_file)
                continue
            if line.startswith("+++") or line.startswith("---"):
                continue
            if line.startswith("+"):
                added += 1
                m_inc = INCLUDE_RE.match(line)
                if m_inc:
                    new_includes += 1
                    inc_target = m_inc.group(1)
                    for src_prefix, bad_inc in self.forbidden_edges:
                        if current_file.startswith(src_prefix) and bad_inc in inc_target:
                            violations.append(
                                f"{current_file} includes forbidden higher layer `{inc_target}`"
                            )
            elif line.startswith("-"):
                removed += 1

        return StructuralMetrics(
            files_touched=len(files),
            lines_added=added,
            lines_removed=removed,
            net_loc_delta=added - removed,
            new_includes=new_includes,
            layer_boundary_violations=violations,
        )


@dataclass(frozen=True)
class PairedHistoryCarrySpec:
    """SWE-Maintain paired protocol (arXiv:2610.14768): compare T_k on human vs agent history."""

    episode_id: str
    task_prev_id: str
    task_next_id: str
    human_base_commit: str
    task_next_instruction: str


@dataclass
class PairedHistoryCarryResult:
    episode_id: str
    arm: str
    control_human_passed: bool
    treatment_agent_passed: bool
    control_loc_changed: int
    treatment_loc_changed: int
    control_files_touched: int
    treatment_files_touched: int

    @property
    def maintenance_penalty_loc_ratio(self) -> float:
        if self.control_loc_changed <= 0:
            return 1.0
        return round(self.treatment_loc_changed / self.control_loc_changed, 3)

    @property
    def architectural_regression(self) -> bool:
        return self.control_human_passed and not self.treatment_agent_passed


@dataclass
class MutationOracleSummary:
    """Adversarial behavioral oracle metrics (arXiv:2611.21797, arXiv:2610.36584)."""

    valid_mutants: int
    killed_mutants: int
    pbt_invariants_passed: int
    pbt_invariants_total: int
    realtime_sanitizer_clean: bool

    @property
    def mutation_score(self) -> float:
        return round(self.killed_mutants / self.valid_mutants, 4) if self.valid_mutants else 0.0

    @property
    def kill_complete(self) -> bool:
        return self.valid_mutants > 0 and self.killed_mutants == self.valid_mutants


@dataclass
class PairwiseMatch:
    match_id: str
    task_id: str
    arm_x: str
    arm_y: str
    winner: str  # "X" | "Y" | "tie"
    rubric_notes: str = ""


class BlindPairwiseArena:
    """Anonymizes passing diffs for blind comparative review and computes Elo ratings."""

    def __init__(self, seed: int = 42, k_factor: float = 32.0) -> None:
        self.rng = random.Random(seed)
        self.k_factor = k_factor

    def build_blind_packet(
        self,
        match_id: str,
        task_id: str,
        arm_a_name: str,
        arm_a_diff: str,
        arm_b_name: str,
        arm_b_diff: str,
        rubric: list[str] | None = None,
    ) -> tuple[dict[str, object], dict[str, str]]:
        swap = bool(self.rng.randint(0, 1))
        if swap:
            cand_x, cand_y = arm_b_diff, arm_a_diff
            key = {"X": arm_b_name, "Y": arm_a_name}
        else:
            cand_x, cand_y = arm_a_diff, arm_b_diff
            key = {"X": arm_a_name, "Y": arm_b_name}

        criteria = rubric or [
            "Boundary isolation (audio thread vs UI/document layers)",
            "Minimalism and clarity (no over-engineering or speculative abstractions)",
            "Idiomatic fit with project design rules (no inline/ternary/comments, clean ownership)",
            "Extensibility under follow-up changes (SWE-Maintain readiness)",
        ]
        packet: dict[str, object] = {
            "match_id": match_id,
            "task_id": task_id,
            "rubric": criteria,
            "candidate_X_diff": cand_x,
            "candidate_Y_diff": cand_y,
        }
        return packet, key

    def compute_elo(self, matches: list[PairwiseMatch]) -> dict[str, float]:
        ratings: dict[str, float] = {}
        for m in matches:
            ratings.setdefault(m.arm_x, 1200.0)
            ratings.setdefault(m.arm_y, 1200.0)
            rx, ry = ratings[m.arm_x], ratings[m.arm_y]
            exp_x = 1.0 / (1.0 + math.pow(10.0, (ry - rx) / 400.0))
            score_x = 1.0 if m.winner == "X" else (0.0 if m.winner == "Y" else 0.5)
            ratings[m.arm_x] = round(rx + self.k_factor * (score_x - exp_x), 1)
            ratings[m.arm_y] = round(ry + self.k_factor * ((1.0 - score_x) - (1.0 - exp_x)), 1)
        return ratings


def save_structural_report(metrics: StructuralMetrics, out_path: Path) -> None:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(asdict(metrics), indent=2) + "\n", encoding="utf-8")
