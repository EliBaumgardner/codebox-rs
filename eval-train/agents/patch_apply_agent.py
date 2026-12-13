"""Harbor agent that applies a patch produced outside the container: the Docker-verifier half of a
host-side arm.

A host-side arm (agy with or without the CodeBox hooks) edits a disposable SequenceTree worktree on
the host, where agy and its sign-in live. `host_arms.py` turns the worktree's changes into one patch
and runs a Harbor trial with this agent, so the patch is graded by the task's own `tests/test.sh` in
the same image, with the same anti-tamper and hidden-test checks, as the containerized arms.

    harbor trials start -p tasks/val/<task> -a agents.patch_apply_agent:PatchApplyAgent \
        --ak patch_path=/abs/path/agent.patch
"""

from __future__ import annotations

from pathlib import Path
from typing import Any

from harbor.agents.base import BaseAgent
from harbor.environments.base import BaseEnvironment
from harbor.models.agent.context import AgentContext

CONTAINER_PATCH_PATH = "/tmp/host-agent.patch"
WORKSPACE_REPO = "/workspace/SequenceTree"


class PatchApplyAgent(BaseAgent):
    def __init__(self, *args: Any, patch_path: str | None = None, **kwargs: Any) -> None:
        super().__init__(*args, **kwargs)
        self._patch_path = Path(patch_path) if patch_path else None

    @staticmethod
    def name() -> str:
        return "patch-apply"

    def version(self) -> str:
        return "1.0.0"

    async def setup(self, environment: BaseEnvironment) -> None:
        return

    async def run(self, instruction: str, environment: BaseEnvironment, context: AgentContext) -> None:
        log = self.logs_dir / "patch-apply.txt"
        if self._patch_path is None or not self._patch_path.is_file() or self._patch_path.stat().st_size == 0:
            log.write_text("empty patch: nothing applied\n", encoding="utf-8")
            raise ValueError("missing or empty submission")
        await environment.upload_file(self._patch_path, CONTAINER_PATCH_PATH)
        result = await environment.exec(
            f"git apply --whitespace=nowarn {CONTAINER_PATCH_PATH}",
            cwd=WORKSPACE_REPO,
        )
        log.write_text(
            f"git apply exit {result.return_code}\n{result.stdout or ''}{result.stderr or ''}",
            encoding="utf-8",
        )
        if result.return_code != 0:
            raise RuntimeError("submission did not apply")
