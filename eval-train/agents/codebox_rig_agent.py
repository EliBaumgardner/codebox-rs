"""Harbor BaseInstalledAgent adapter for the Rust `codebox-rig` headless CLI.

Run locally with:
    harbor run -p tasks/val -a agents.codebox_rig_agent:CodeboxRigAgent -m gemini/gemini-flash-latest
"""

from __future__ import annotations

import json
import os
import shlex
from pathlib import Path
from typing import Any

from harbor.agents.agent_auth_resolution import ModelConnectionSpec, ProviderAccess
from harbor.agents.capabilities import AgentCapabilities
from harbor.agents.installed.base import BaseInstalledAgent, with_prompt_template
from harbor.environments.base import BaseEnvironment
from harbor.models.agent.context import AgentContext
from harbor.models.model_api_format import ModelApiFormat
from harbor.models.trajectories import (
    Agent,
    FinalMetrics,
    Metrics,
    Observation,
    ObservationResult,
    Step,
    ToolCall,
    Trajectory,
)
from harbor.utils.trajectory_utils import format_trajectory_json

CONTAINER_BIN_PATH = "/usr/local/bin/codebox-rig"
CONTAINER_TRACE_PATH = "/logs/agent/run_trace.jsonl"
CONTAINER_CONFIG_DIR = "/tmp/codebox-rig-cfg"


class CodeboxRigAgent(BaseInstalledAgent):
    """Runs `codebox-rig -p <instruction> --json --trace-out ...` inside a Harbor sandbox
    and converts its JSONL RunTrace into Harbor's ATIF-v1.8 `trajectory.json`.
    """

    capabilities = AgentCapabilities(atif=True, base_url=True)

    MODEL_CONNECTION = ModelConnectionSpec(
        default_provider="openai",
        agent_provider_access=ProviderAccess(
            api_key_candidate_names=[
                "CODEBOX_API_KEY",
                "GEMINI_API_KEY",
                "OPENAI_API_KEY",
                "ANTHROPIC_API_KEY",
            ],
            base_url_candidate_names=["CODEBOX_BASE_URL", "OPENAI_BASE_URL"],
        ),
        supported_api_formats=[
            ModelApiFormat.OPENAI_CHAT_COMPLETIONS,
            ModelApiFormat.ANTHROPIC_MESSAGES,
        ],
        default_api_format_by_provider={
            "anthropic": ModelApiFormat.ANTHROPIC_MESSAGES,
            "default": ModelApiFormat.OPENAI_CHAT_COMPLETIONS,
        },
        api_key_destination_names={"default": "CODEBOX_API_KEY"},
        base_url_destination_names={"default": "CODEBOX_BASE_URL"},
    )

    def __init__(
        self,
        *args: Any,
        binary_host_path: str | None = None,
        turn_profile_path: str | None = None,
        inquiry_prompt_path: str | None = None,
        analyst_prompt_path: str | None = None,
        **kwargs: Any,
    ) -> None:
        super().__init__(*args, **kwargs)
        self._binary_host_path = binary_host_path or os.getenv("CODEBOX_RIG_LINUX_BIN")
        self._turn_profile_path = turn_profile_path
        self._inquiry_prompt_path = inquiry_prompt_path
        self._analyst_prompt_path = analyst_prompt_path

    @staticmethod
    def name() -> str:
        return "codebox-rig"

    def version(self) -> str | None:
        return "0.1.0"

    async def install(self, environment: BaseEnvironment) -> None:
        if self._binary_host_path:
            if not Path(self._binary_host_path).is_file():
                raise FileNotFoundError(self._binary_host_path)
            await environment.upload_file(self._binary_host_path, CONTAINER_BIN_PATH)
            await self.exec_as_root(environment, command=f"chmod +x {CONTAINER_BIN_PATH}")
            return

        await self.exec_as_agent(
            environment,
            command=f"command -v codebox-rig >/dev/null 2>&1 || test -x {CONTAINER_BIN_PATH}",
        )

    async def configure(self, environment: BaseEnvironment) -> None:
        await self.exec_as_agent(
            environment,
            command=f"mkdir -p {CONTAINER_CONFIG_DIR} /logs/agent",
        )
        for host_path, remote_name in (
            (self._turn_profile_path, "turn_profile.toml"),
            (self._inquiry_prompt_path, "inquiry_prompt.md"),
            (self._analyst_prompt_path, "analyst_prompt.md"),
        ):
            if host_path:
                if not Path(host_path).is_file():
                    raise FileNotFoundError(host_path)
                await environment.upload_file(host_path, f"{CONTAINER_CONFIG_DIR}/{remote_name}")

    @with_prompt_template
    async def run(
        self,
        instruction: str,
        environment: BaseEnvironment,
        context: AgentContext,
    ) -> None:
        conn = self.model_connection
        env_vars: dict[str, str] = dict(conn.env)
        env_vars["CODEBOX_MODEL"] = conn.model_id
        env_vars["CODEBOX_PROVIDER"] = conn.provider
        if conn.execution_base_url:
            env_vars["CODEBOX_BASE_URL"] = conn.execution_base_url

        cmd_parts = [
            "codebox-rig",
            "-p",
            shlex.quote(instruction),
            "--json",
            "--trace-out",
            shlex.quote(CONTAINER_TRACE_PATH),
        ]
        if self._turn_profile_path:
            cmd_parts += ["--turn-profile", f"{CONTAINER_CONFIG_DIR}/turn_profile.toml"]
        if self._inquiry_prompt_path:
            cmd_parts += ["--inquiry-prompt", f"{CONTAINER_CONFIG_DIR}/inquiry_prompt.md"]
        if self._analyst_prompt_path:
            cmd_parts += ["--analyst-prompt", f"{CONTAINER_CONFIG_DIR}/analyst_prompt.md"]

        await self.exec_as_agent(
            environment,
            command=" ".join(cmd_parts),
            env=env_vars,
        )

    def populate_context_post_run(self, context: AgentContext) -> None:
        trace_file = self.logs_dir / "run_trace.jsonl"
        if not trace_file.is_file():
            return

        events = [
            json.loads(line)
            for line in trace_file.read_text(encoding="utf-8").splitlines()
            if line.strip()
        ]
        if not events:
            return

        steps: list[Step] = []
        total_prompt = 0
        total_completion = 0
        total_cost = 0.0
        session_id = str(events[0].get("session_id", "codebox-rig-session"))

        for idx, ev in enumerate(events, start=1):
            tool_calls = [
                ToolCall(
                    tool_call_id=tc["id"],
                    function_name=tc["name"],
                    arguments=tc.get("arguments", {}),
                )
                for tc in ev.get("tool_calls", [])
            ] or None
            obs_results = [
                ObservationResult(
                    source_call_id=obs["call_id"],
                    content=str(obs.get("content", "")),
                )
                for obs in ev.get("observations", [])
            ]
            observation = Observation(results=obs_results) if obs_results else None

            usage = ev.get("usage") or {}
            p_tok = int(usage.get("prompt_tokens", 0))
            c_tok = int(usage.get("completion_tokens", 0))
            cost = float(usage.get("cost_usd", 0.0))
            total_prompt += p_tok
            total_completion += c_tok
            total_cost += cost

            step_metrics = (
                Metrics(
                    prompt_tokens=p_tok,
                    completion_tokens=c_tok,
                    cost_usd=cost if cost > 0 else None,
                )
                if (p_tok or c_tok or cost)
                else None
            )

            steps.append(
                Step(
                    step_id=idx,
                    source=ev.get("source", "agent"),
                    message=str(ev.get("message", "")),
                    tool_calls=tool_calls,
                    observation=observation,
                    metrics=step_metrics,
                    extra=ev.get("extra") or None,
                )
            )

        trajectory = Trajectory(
            schema_version="ATIF-v1.8",
            session_id=session_id,
            agent=Agent(
                name=self.name(),
                version=self.version() or "0.1.0",
                model_name=self.model_name,
            ),
            steps=steps,
            final_metrics=FinalMetrics(
                total_prompt_tokens=total_prompt,
                total_completion_tokens=total_completion,
                total_cost_usd=total_cost if total_cost > 0 else None,
                total_steps=len(steps),
            ),
        )

        out_path = self.logs_dir / "trajectory.json"
        out_path.write_text(format_trajectory_json(trajectory.to_json_dict()), encoding="utf-8")

        context.n_input_tokens = total_prompt
        context.n_output_tokens = total_completion
        if total_cost > 0:
            context.cost_usd = total_cost
