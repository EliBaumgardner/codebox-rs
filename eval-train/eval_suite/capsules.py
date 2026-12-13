"""Git-backed Failure-Capsule Ledger reader & promoter (Phase B).

Promotes secret-scrubbed failure capsules from `.codebox/eval-ledger/capsules/<id>.json` into:
  - Option A1: Harbor Level 2 commit-replay task (`scaffold-replay`)
  - Option A2: Git-native zero-server Promptfoo YAML assertion
  - Option B:  OpenTelemetry / Langfuse-compatible JSONL dataset export
"""

from __future__ import annotations

import json
import re
from collections import defaultdict
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any

from eval_suite.functional import CommitReplaySpec, scaffold_commit_replay_task

SECRET_PATTERNS = [
    re.compile(r"Bearer\s+[A-Za-z0-9._\-]+"),
    re.compile(r"\b(?:sk-ant-|sk-proj-|sk-|AIza|ghp_|gho_|github_pat_|xoxb-|xoxp-)[A-Za-z0-9_\-]{8,}\b"),
    re.compile(r"(CODEBOX_API_KEY|OPENAI_API_KEY|ANTHROPIC_API_KEY|GEMINI_API_KEY)=[^\s\"',}]+"),
]


def scrub_secrets(text: str) -> str:
    out = text
    out = SECRET_PATTERNS[0].sub("Bearer [REDACTED]", out)
    out = SECRET_PATTERNS[1].sub("[REDACTED_SECRET]", out)
    out = SECRET_PATTERNS[2].sub(r"\1=[REDACTED]", out)
    return out


def assign_split(seed: str) -> str:
    """Deterministic 50% evolve / 25% val / 25% heldout split via 64-bit FNV-1a (mirrors Rust)."""
    h = 0xCBF29CE484222325
    for b in seed.encode("utf-8"):
        h ^= b
        h = (h * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    rem = h % 4
    if rem in (0, 1):
        return "evolve"
    if rem == 2:
        return "val"
    return "heldout"


@dataclass
class FailureCapsule:
    id: str
    timestamp: int
    repo: str
    commit: str
    prompt: str
    turn_profile: str
    subject: str
    cause: str
    split: str = "auto"
    diff_path: str | None = None
    trace_path: str | None = None

    def normalized(self) -> FailureCapsule:
        split = (
            self.split
            if self.split in ("evolve", "val", "heldout")
            else assign_split(f"{self.id}:{self.repo}:{self.subject}:{self.cause}")
        )
        return FailureCapsule(
            id=self.id,
            timestamp=self.timestamp,
            repo=self.repo,
            commit=self.commit,
            diff_path=self.diff_path,
            prompt=scrub_secrets(self.prompt),
            turn_profile=self.turn_profile,
            trace_path=self.trace_path,
            subject=scrub_secrets(self.subject),
            cause=scrub_secrets(self.cause),
            split=split,
        )


def load_capsule(path: Path) -> FailureCapsule:
    raw = json.loads(path.read_text(encoding="utf-8"))
    return FailureCapsule(**raw).normalized()


def load_all_capsules(capsules_dir: Path) -> list[FailureCapsule]:
    if not capsules_dir.is_dir():
        return []
    out = [load_capsule(p) for p in sorted(capsules_dir.glob("*.json"))]
    out.sort(key=lambda c: (c.timestamp, c.id))
    return out


def group_capsules_by_subject_cause(
    capsules: list[FailureCapsule],
) -> dict[tuple[str, str], list[FailureCapsule]]:
    groups: dict[tuple[str, str], list[FailureCapsule]] = defaultdict(list)
    for c in capsules:
        groups[(c.subject, c.cause)].append(c)
    return dict(groups)


def promote_capsule_to_harbor(
    capsule: FailureCapsule,
    tasks_root: Path,
    *,
    parent_commit: str | None = None,
    hidden_test_patch: str = "",
) -> Path:
    cap = capsule.normalized()
    parent = parent_commit or cap.commit
    if not re.fullmatch(r"[a-fA-F0-9]{7,64}", parent):
        raise ValueError("supply the verified pre-turn revision with --parent-commit")
    if capsule.split == "heldout":
        raise ValueError("a handpicked case cannot establish an unseen result")
    safe_id = re.sub(r"[^a-zA-Z0-9_-]+", "-", cap.id).strip("-").lower()
    task_id = f"cap-{safe_id}" if not safe_id.startswith("cap-") else safe_id
    # The recorded commit is a starting point, never a presumed solution.
    spec = CommitReplaySpec(
        task_id=task_id,
        split="evolve",
        repo_name=cap.repo,
        parent_commit=parent,
        solution_commit="unverified",
        problem_statement=cap.prompt,
    )
    return scaffold_commit_replay_task(spec, tasks_root, hidden_test_patch=hidden_test_patch)


def promote_capsule_to_promptfoo(capsule: FailureCapsule, out_dir: Path) -> Path:
    """Emit a git-native, zero-server Promptfoo YAML regression case."""
    cap = capsule.normalized()
    out_dir.mkdir(parents=True, exist_ok=True)
    safe_id = re.sub(r"[^a-zA-Z0-9_-]+", "-", cap.id).strip("-").lower()
    out_path = out_dir / f"{safe_id}.yaml"
    escaped_prompt = json.dumps(cap.prompt)
    yaml_body = (
        f"# Promoted from failure capsule {cap.id} (split={cap.split})\n"
        f"description: \"Regression [{cap.subject}/{cap.cause}] from {cap.repo}@{cap.commit}\"\n"
        f"tests:\n"
        f"  - vars:\n"
        f"      prompt: {escaped_prompt}\n"
        f"      turn_profile: {json.dumps(cap.turn_profile)}\n"
        f"      repo: {json.dumps(cap.repo)}\n"
        f"      commit: {json.dumps(cap.commit)}\n"
        f"      split: {json.dumps(cap.split)}\n"
        f"    assert:\n"
        f"      - type: is-json\n"
        f"      - type: javascript\n"
        f"        value: |\n"
        f"          const out = JSON.parse(output);\n"
        f"          return out && out.engine === 'rust' && out.policy != null;\n"
    )
    out_path.write_text(yaml_body, encoding="utf-8")
    return out_path


def export_capsules_otel_jsonl(capsules: list[FailureCapsule], out_path: Path) -> Path:
    """Export capsules as OpenTelemetry/Langfuse-compatible JSONL spans."""
    out_path.parent.mkdir(parents=True, exist_ok=True)
    lines: list[str] = []
    for cap in capsules:
        c = cap.normalized()
        span: dict[str, Any] = {
            "trace_id": f"codebox-capsule-{c.id}",
            "span_name": f"failure_capsule.{c.subject}.{c.cause}",
            "timestamp": c.timestamp,
            "attributes": {
                "codebox.repo": c.repo,
                "codebox.commit": c.commit,
                "codebox.split": c.split,
                "codebox.turn_profile": c.turn_profile,
                "codebox.subject": c.subject,
                "codebox.cause": c.cause,
                "codebox.trace_path": c.trace_path,
            },
            "input": {"prompt": c.prompt},
            "capsule": asdict(c),
        }
        lines.append(json.dumps(span))
    out_path.write_text("\n".join(lines) + ("\n" if lines else ""), encoding="utf-8")
    return out_path
