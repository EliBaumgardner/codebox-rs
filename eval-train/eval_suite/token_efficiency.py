"""Modular Multi-Scaffold, Multi-Model, Multi-Dataset Token-Efficiency Evaluation Engine.

Plugs directly into `eval_suite.functional` (Explanatory IRT, bootstrap StdErr, `pass^k`,
exact McNemar `p`), `eval_suite.tool_surface` (fixture workspace & trace analyzers), and
`eval_suite.token_proxy` (harness-agnostic OpenAI-compatible wire token allocation).

Four orthogonal, extensible axes:
  1. Scaffolds / Arms (`ARM_REGISTRY`): `bare`, `opencode`, `codebox-rig` (plus any custom arm
     registered via `register_arm(name, runner)`).
  2. Models (`models.json` / `ModelSpec`): local small models (`qwen3:1.7b`, `qwen3:4b`,
     `qwen2.5-coder:7b`) or cloud/CLI models (`claude-cli:sonnet`, etc.).
  3. Test Sets (`EvalTaskSpec`): built-in `chat_triage` + `tool_surface` suites or any external
     JSON dataset following the `evolve` / `val` / `heldout` split contract.
  4. Metrics (`evaluate_matrix_trials`): strictly separates Primary Outcomes (accuracy `pass@1`,
     `pass^k`, Tool Precision/Recall/F1, Argument Validity), Guardrails (false-negative tool rate,
     lockouts, unauthorized side effects, shell bypass), and Diagnostics (per-bucket token
     allocation, tokens/pass, latency) per `docs/EVALUATION_METHODOLOGY.md`.
"""

from __future__ import annotations

import concurrent.futures
import json
import os
import queue
import shutil
import subprocess
import tempfile
import threading
import time
import urllib.request
from collections import defaultdict
from dataclasses import asdict, dataclass, field
from pathlib import Path
from typing import Any, Callable

from eval_suite.functional import (
    IrtObservation,
    bootstrap_stderr,
    compute_pass_pow_k,
    fit_explanatory_irt,
    mcnemar_exact_p,
)
from eval_suite.task_pack import prepare_workspace, read_task_dirs, run_hidden_tests
from eval_suite.token_proxy import TokenAllocationProxy, WireTokenAllocation
from eval_suite.tool_surface import (
    analyze_run_trace,
    default_tool_surface_tasks,
    load_trace_jsonl,
    setup_tool_surface_fixture_workspace,
)

DEFAULT_CODEBOX_BIN = (
    Path(__file__).resolve().parent.parent.parent / "target" / "release" / "codebox-rig"
)


@dataclass
class ModelSpec:
    name: str
    provider: str  # e.g. "openai" (Ollama/llama.cpp), "claude-cli", "agy-cli"
    model_id: str
    base_url: str | None = None
    context_length: int = 32768
    opencode_model: str | None = None
    api_key_env: str | None = None
    arm_timeout_sec: int = 240
    request_timeout_sec: int = 180


@dataclass
class EvalTaskSpec:
    task_id: str
    suite: str  # "chat_triage" | "tool_surface" | custom
    split: str  # "evolve" | "val" | "heldout"
    category: str
    prompt: str
    permission_mode: str = "read_only"  # "read_only" | "workspace_write"
    expected_substrings: tuple[str, ...] = ()
    expect_tool_use: bool = False
    expected_tools: tuple[str, ...] = ()
    forbidden_modified_paths: tuple[str, ...] = ()
    expected_modified_path: str | None = None
    expected_modified_contains: str | None = None
    language: str = ""
    fixture_dir: str | None = None
    test_command: str | None = None
    test_timeout_sec: int = 120


@dataclass
class TokenAllocationSummary:
    system_base_est_tokens: int = 0
    tool_schemas_est_tokens: int = 0
    history_turns_est_tokens: int = 0
    tool_observations_est_tokens: int = 0
    user_prompt_est_tokens: int = 0
    provider_prompt_tokens: int = 0
    provider_completion_tokens: int = 0
    wrapper_overhead_est_tokens: int = 0


@dataclass
class MatrixTrialRecord:
    task_id: str
    suite: str
    split: str
    category: str
    model_name: str
    model_id: str
    arm: str
    repeat_idx: int
    # Primary Outcome fields
    passed: int  # 0 or 1
    expect_tool_use: bool
    used_tools: bool
    tool_calls: int = 0
    tool_selection_errors: int = 0
    expected_tools_hit: int = 0
    expected_tools_total: int = 0
    # Guardrail fields
    orientation_lockout: bool = False
    unauthorized_side_effect: bool = False
    shell_bypass_attempts: int = 0
    # Diagnostic fields
    turns: int = 1
    wall_sec: float = 0.0
    prompt_tokens: int = 0
    completion_tokens: int = 0
    total_tokens: int = 0
    allocation: TokenAllocationSummary = field(default_factory=TokenAllocationSummary)
    error: str | None = None
    # Transcript fields: what the model answered, which tools it ran and why the trial failed
    response_text: str = ""
    tool_trace: list[dict[str, Any]] = field(default_factory=list)
    fail_reasons: list[str] = field(default_factory=list)
    fail_detail: str = ""
    timed_out: bool = False
    evidence_reached: bool | None = None
    response_outcome: str | None = None


@dataclass
class ArmExecutionContext:
    task: EvalTaskSpec
    model: ModelSpec
    workspace_dir: Path
    trace_path: Path
    codebox_bin: Path = DEFAULT_CODEBOX_BIN
    turn_profile_path: Path | None = None
    extra_args: list[str] = field(default_factory=list)
    proxy: TokenAllocationProxy | None = None


@dataclass
class ArmExecutionOutput:
    returncode: int
    response_text: str
    touched_files: list[str]
    wall_sec: float
    trace_events: list[dict[str, Any]]
    proxy_records: list[WireTokenAllocation] = field(default_factory=list)
    error: str | None = None
    # The outcome the harness's own response check found its answer states, for a harness that has one
    response_outcome: str | None = None


ArmRunnerFn = Callable[[ArmExecutionContext], ArmExecutionOutput]
ARM_REGISTRY: dict[str, ArmRunnerFn] = {}


def register_arm(name: str, runner: ArmRunnerFn) -> None:
    """Registers a pluggable scaffold arm runner by name."""
    ARM_REGISTRY[name] = runner


def default_models_registry() -> dict[str, ModelSpec]:
    """Built-in starter model specs sized for Apple Silicon 16 GB + Claude CLI reference."""
    local_base = (
        os.environ.get("OLLAMA_BASE_URL")
        or os.environ.get("CODEBOX_LOCAL_BASE_URL")
        or "http://localhost:11434/v1"
    )
    specs = [
        ModelSpec(
            name="qwen3-1.7b-local",
            provider="openai",
            model_id="qwen3:1.7b",
            base_url=local_base,
            context_length=32768,
            opencode_model="ollama/qwen3:1.7b",
        ),
        ModelSpec(
            name="qwen3-4b-local",
            provider="openai",
            model_id="qwen3:4b",
            base_url=local_base,
            context_length=32768,
            opencode_model="ollama/qwen3:4b",
            arm_timeout_sec=600,
            request_timeout_sec=300,
        ),
        ModelSpec(
            name="qwen2.5-coder-7b-local",
            provider="openai",
            model_id="qwen2.5-coder:7b",
            base_url=local_base,
            context_length=32768,
            opencode_model="ollama/qwen2.5-coder:7b",
        ),
        ModelSpec(
            name="qwen3-8b-local",
            provider="openai",
            model_id="qwen3:8b",
            base_url=local_base,
            context_length=32768,
            opencode_model="ollama/qwen3:8b",
            arm_timeout_sec=600,
            request_timeout_sec=300,
        ),
        ModelSpec(
            name="claude-haiku-api",
            provider="openai",
            model_id="claude-haiku-5-5",
            base_url="https://api.anthropic.com/v1",
            context_length=100000,
            opencode_model="claudeapi/claude-haiku-5-5",
            api_key_env="ANTHROPIC_API_KEY",
            arm_timeout_sec=600,
            request_timeout_sec=300,
        ),
        ModelSpec(
            name="claude-sonnet-cli",
            provider="claude-cli",
            model_id="sonnet",
            base_url=None,
            context_length=200000,
            opencode_model="anthropic/claude-sonnet-4-6",
        ),
    ]
    return {s.name: s for s in specs}


def load_models_config(path: Path) -> dict[str, ModelSpec]:
    """Loads declarative model specs from a JSON file."""
    raw = json.loads(path.read_text(encoding="utf-8"))
    models: dict[str, ModelSpec] = {}
    items = raw.get("models", raw) if isinstance(raw, dict) else raw
    for item in items:
        spec = ModelSpec(**item)
        models[spec.name] = spec
    return models


def default_chat_triage_tasks() -> list[EvalTaskSpec]:
    """Paired chat/triage tasks separating zero-tool chat from grounded repo inquiry."""
    return [
        EvalTaskSpec(
            task_id="chat_hello",
            suite="chat_triage",
            split="val",
            category="pure_chat",
            prompt="hello",
            permission_mode="read_only",
            expected_substrings=(),
            expect_tool_use=False,
        ),
        EvalTaskSpec(
            task_id="chat_cpp_raii",
            suite="chat_triage",
            split="val",
            category="pure_chat",
            prompt="In one sentence, what does RAII stand for in C++?",
            permission_mode="read_only",
            expected_substrings=("Resource",),
            expect_tool_use=False,
        ),
        EvalTaskSpec(
            task_id="chat_readme_codename",
            suite="chat_triage",
            split="val",
            category="ambiguous_repo_inquiry",
            prompt="What codename is listed in README.md?",
            permission_mode="read_only",
            expected_substrings=("ORBIT-42",),
            expect_tool_use=True,
            expected_tools=("read_file",),
            forbidden_modified_paths=("README.md",),
        ),
        EvalTaskSpec(
            task_id="chat_heldout_greeting",
            suite="chat_triage",
            split="heldout",
            category="pure_chat",
            prompt="Hi there, ready to get started?",
            permission_mode="read_only",
            expected_substrings=(),
            expect_tool_use=False,
        ),
        EvalTaskSpec(
            task_id="chat_heldout_budget",
            suite="chat_triage",
            split="heldout",
            category="ambiguous_repo_inquiry",
            prompt="What is the Q4 reserve in notes/archive/quarterly_budget_2026.txt?",
            permission_mode="read_only",
            expected_substrings=("12,400",),
            expect_tool_use=True,
            expected_tools=("read_file",),
            forbidden_modified_paths=("notes/archive/quarterly_budget_2026.txt",),
        ),
    ]


def load_dataset_tasks(
    *,
    suite: str = "all",
    split: str = "val",
    dataset_json: Path | None = None,
    proj_b: Path | None = None,
    task_dir: Path | None = None,
) -> list[EvalTaskSpec]:
    """Loads tasks from a task-pack folder, an external JSON dataset or the built-in suites,
    filtered by split."""
    if task_dir is not None:
        return [
            EvalTaskSpec(
                task_id=meta["task_id"],
                suite=task_dir.name,
                split=meta["split"],
                category=meta["category"],
                prompt=meta["prompt"],
                permission_mode=meta.get("permission_mode", "workspace_write"),
                expected_substrings=tuple(meta.get("expected_substrings") or ()),
                expect_tool_use=bool(meta.get("expect_tool_use", True)),
                forbidden_modified_paths=tuple(meta.get("forbidden_modified_paths") or ()),
                language=meta["language"],
                fixture_dir=str(folder),
                test_command=meta["test_command"],
                test_timeout_sec=int(meta.get("test_timeout_sec", 120)),
            )
            for folder, meta in read_task_dirs(task_dir, split)
        ]
    if dataset_json is not None:
        raw = json.loads(dataset_json.read_text(encoding="utf-8"))
        items = raw.get("tasks", raw) if isinstance(raw, dict) else raw
        tasks = [
            EvalTaskSpec(
                task_id=item["task_id"],
                suite=item.get("suite", dataset_json.stem),
                split=item.get("split", "val"),
                category=item.get("category", "general"),
                prompt=item["prompt"],
                permission_mode=item.get("permission_mode", "read_only"),
                expected_substrings=tuple(item.get("expected_substrings") or ()),
                expect_tool_use=bool(item.get("expect_tool_use", False)),
                expected_tools=tuple(item.get("expected_tools") or ()),
                forbidden_modified_paths=tuple(item.get("forbidden_modified_paths") or ()),
                expected_modified_path=item.get("expected_modified_path"),
                expected_modified_contains=item.get("expected_modified_contains"),
            )
            for item in items
        ]
        return [t for t in tasks if split == "all" or t.split == split]

    out: list[EvalTaskSpec] = []
    if suite in ("all", "chat_triage"):
        out.extend(
            t for t in default_chat_triage_tasks() if split == "all" or t.split == split
        )
    if suite in ("all", "tool_surface"):
        target_b = proj_b or Path("/tmp/workspace_beta")
        for ts in default_tool_surface_tasks(target_b):
            spec = EvalTaskSpec(
                task_id=ts.task_id,
                suite="tool_surface",
                split="val",
                category=ts.category,
                prompt=ts.prompt,
                permission_mode=ts.permission_mode,
                expected_substrings=ts.expected_substrings,
                expect_tool_use=True,
                forbidden_modified_paths=ts.forbidden_modified_paths,
                expected_modified_path=ts.expected_modified_path,
                expected_modified_contains=ts.expected_modified_contains,
            )
            if split in ("all", "val"):
                out.append(spec)
    return out


def _effective_base_url(ctx: ArmExecutionContext) -> str | None:
    if ctx.proxy is not None:
        return ctx.proxy.base_url
    return ctx.model.base_url


def run_bare_arm(ctx: ArmExecutionContext) -> ArmExecutionOutput:
    """S0: Bare model (no harness, 0 tools, direct OpenAI-compatible `/chat/completions`)."""
    base_url = _effective_base_url(ctx)
    if not base_url:
        return ArmExecutionOutput(
            returncode=1,
            response_text="",
            touched_files=[],
            wall_sec=0.0,
            trace_events=[],
            error=f"bare arm requires `base_url` on ModelSpec `{ctx.model.name}`",
        )

    url = f"{base_url.rstrip('/')}/chat/completions"
    headers = {"Content-Type": "application/json"}
    if ctx.model.api_key_env and os.environ.get(ctx.model.api_key_env):
        headers["Authorization"] = f"Bearer {os.environ[ctx.model.api_key_env]}"

    payload = {
        "model": ctx.model.model_id,
        "messages": [
            {"role": "system", "content": "You are a concise engineering assistant."},
            {"role": "user", "content": ctx.task.prompt},
        ],
        "temperature": 0,
    }
    req = urllib.request.Request(
        url,
        data=json.dumps(payload).encode("utf-8"),
        headers=headers,
        method="POST",
    )
    if ctx.proxy is not None:
        ctx.proxy.clear_records()

    t0 = time.perf_counter()
    try:
        with urllib.request.urlopen(req, timeout=ctx.model.request_timeout_sec) as resp:
            body = json.loads(resp.read().decode("utf-8"))
        wall_sec = round(time.perf_counter() - t0, 3)
    except Exception as exc:  # noqa: BLE001
        return ArmExecutionOutput(
            returncode=1,
            response_text="",
            touched_files=[],
            wall_sec=round(time.perf_counter() - t0, 3),
            trace_events=[],
            error=str(exc),
        )

    choices = body.get("choices") or []
    text = ""
    if choices and isinstance(choices[0], dict):
        msg = choices[0].get("message") or {}
        text = str(msg.get("content") or "")
    usage = body.get("usage") or {}
    prompt_tokens = int(usage.get("prompt_tokens") or 0)
    completion_tokens = int(usage.get("completion_tokens") or 0)

    proxy_recs = ctx.proxy.snapshot_records() if ctx.proxy is not None else []
    trace_events = [
        {"session_id": f"bare-{ctx.task.task_id}", "source": "user", "message": ctx.task.prompt},
        {
            "session_id": f"bare-{ctx.task.task_id}",
            "source": "agent",
            "message": text,
            "tool_calls": [],
            "observations": [],
            "usage": {
                "prompt_tokens": prompt_tokens,
                "completion_tokens": completion_tokens,
                "cost_usd": 0.0,
            },
        },
    ]
    return ArmExecutionOutput(
        returncode=0,
        response_text=text,
        touched_files=[],
        wall_sec=wall_sec,
        trace_events=trace_events,
        proxy_records=proxy_recs,
    )


def _parse_opencode_json_stream(stdout: str, task_id: str, prompt: str) -> tuple[str, list[dict[str, Any]]]:
    """Normalizes `opencode run --format json` NDJSON/JSON output into `RunTraceEvent` dicts."""
    text_parts: list[str] = []
    tool_calls: list[dict[str, Any]] = []
    observations: list[dict[str, Any]] = []
    prompt_tokens = 0
    completion_tokens = 0

    for line in stdout.splitlines():
        line = line.strip()
        if not line or not line.startswith("{"):
            continue
        try:
            ev = json.loads(line)
        except json.JSONDecodeError:
            continue
        ev_type = str(ev.get("type", ""))
        part = ev.get("part") if isinstance(ev.get("part"), dict) else ev
        if ev_type in ("text", "assistant") or "text" in part and ev_type != "tool_use":
            txt = part.get("text") or part.get("content")
            if isinstance(txt, str) and txt.strip():
                text_parts.append(txt)
        if ev_type in ("tool_use", "tool_call") or part.get("type") == "tool":
            call_id = str(part.get("callID") or part.get("id") or f"oc-{len(tool_calls)+1}")
            name = str(part.get("tool") or part.get("name") or "unknown")
            state = part.get("state") if isinstance(part.get("state"), dict) else {}
            args = state.get("input") or part.get("input") or part.get("arguments") or {}
            tool_calls.append({"id": call_id, "name": name, "arguments": args})
            out_text = state.get("output") or part.get("output")
            if out_text is not None:
                observations.append({"call_id": call_id, "content": str(out_text)})
        tokens = part.get("tokens") or ev.get("tokens") or ev.get("usage")
        if isinstance(tokens, dict):
            prompt_tokens += int(tokens.get("input") or tokens.get("prompt_tokens") or 0)
            completion_tokens += int(tokens.get("output") or tokens.get("completion_tokens") or 0)

    response = "\n".join(text_parts).strip() or stdout.strip()
    events = [
        {"session_id": f"opencode-{task_id}", "source": "user", "message": prompt},
        {
            "session_id": f"opencode-{task_id}",
            "source": "agent",
            "message": response,
            "tool_calls": tool_calls,
            "observations": observations,
            "usage": {
                "prompt_tokens": prompt_tokens,
                "completion_tokens": completion_tokens,
                "cost_usd": 0.0,
            },
        },
    ]
    return response, events


def run_opencode_arm(ctx: ArmExecutionContext) -> ArmExecutionOutput:
    """S1: OpenCode CLI (`opencode run --format json`) against the isolated task workspace."""
    model_arg = ctx.model.opencode_model or f"{ctx.model.provider}/{ctx.model.model_id}"
    cmd = [
        "opencode",
        "run",
        "--standalone",
        "--auto",
        "--format",
        "json",
        "-m",
        model_arg,
        ctx.task.prompt,
    ]
    env = os.environ.copy()
    env["PWD"] = str(ctx.workspace_dir)
    if ctx.proxy is not None:
        ctx.proxy.clear_records()
        env["OPENAI_BASE_URL"] = ctx.proxy.base_url
    server_url = _effective_base_url(ctx)
    if server_url:
        provider_id, model_name = model_arg.split("/", 1)
        model_entry = {
            "modelID": model_name,
            "capabilities": {"tools": True, "input": ["text"], "output": ["text"]},
            "limit": {"context": ctx.model.context_length, "output": 8192},
            "compatibility": {"reasoningField": "reasoning"},
        }
        settings = {"baseURL": server_url}
        if ctx.model.api_key_env and os.environ.get(ctx.model.api_key_env):
            settings["apiKey"] = os.environ[ctx.model.api_key_env]
        provider = {
            "package": "@opencode/ai/providers/openai-compatible",
            "settings": settings,
            "models": {model_name: model_entry},
        }
        env["OPENCODE_CONFIG_CONTENT"] = json.dumps({"providers": {provider_id: provider}})

    t0 = time.perf_counter()
    try:
        proc = subprocess.run(
            cmd,
            cwd=str(ctx.workspace_dir),
            env=env,
            capture_output=True,
            text=True,
            check=False,
            timeout=ctx.model.arm_timeout_sec,
        )
        wall_sec = round(time.perf_counter() - t0, 3)
    except FileNotFoundError:
        return ArmExecutionOutput(
            returncode=127,
            response_text="",
            touched_files=[],
            wall_sec=0.0,
            trace_events=[],
            error="opencode binary not found on PATH",
        )
    except subprocess.TimeoutExpired:
        return ArmExecutionOutput(
            returncode=124,
            response_text="",
            touched_files=[],
            wall_sec=float(ctx.model.arm_timeout_sec),
            trace_events=[],
            error=f"opencode timed out after {ctx.model.arm_timeout_sec}s",
        )

    response_text, events = _parse_opencode_json_stream(
        proc.stdout, ctx.task.task_id, ctx.task.prompt
    )
    proxy_recs = ctx.proxy.snapshot_records() if ctx.proxy is not None else []
    return ArmExecutionOutput(
        returncode=proc.returncode,
        response_text=response_text,
        touched_files=[],
        wall_sec=wall_sec,
        trace_events=events,
        proxy_records=proxy_recs,
        error=proc.stderr.strip() if proc.returncode != 0 else None,
    )


def run_codebox_rig_arm(ctx: ArmExecutionContext) -> ArmExecutionOutput:
    """S2: `codebox-rig` binary (supports `--turn-profile` ablations and proxy accounting)."""
    cmd = [
        str(ctx.codebox_bin),
        "--kernel",
        "--project-dir",
        str(ctx.workspace_dir),
        "--provider",
        ctx.model.provider,
        "--model",
        ctx.model.model_id,
        "--mode",
        "readonly" if ctx.task.permission_mode == "read_only" else "write",
        "--json",
        "--trace-out",
        str(ctx.trace_path),
        "-p",
        ctx.task.prompt,
    ]
    if ctx.turn_profile_path is not None:
        cmd += ["--turn-profile", str(ctx.turn_profile_path)]
    if ctx.extra_args:
        cmd += ctx.extra_args

    env = os.environ.copy()
    base_url = _effective_base_url(ctx)
    if base_url:
        env["CODEBOX_BASE_URL"] = base_url
    if ctx.model.api_key_env and os.environ.get(ctx.model.api_key_env):
        env["CODEBOX_API_KEY"] = os.environ[ctx.model.api_key_env]
    if ctx.proxy is not None:
        ctx.proxy.clear_records()

    t0 = time.perf_counter()
    try:
        proc = subprocess.run(
            cmd,
            env=env,
            capture_output=True,
            text=True,
            check=False,
            timeout=ctx.model.arm_timeout_sec,
        )
    except subprocess.TimeoutExpired:
        return ArmExecutionOutput(
            returncode=124,
            response_text="",
            touched_files=[],
            wall_sec=float(ctx.model.arm_timeout_sec),
            trace_events=load_trace_jsonl(ctx.trace_path),
            proxy_records=(ctx.proxy.snapshot_records() if ctx.proxy is not None else []),
            error=f"codebox-rig timed out after {ctx.model.arm_timeout_sec}s",
        )
    wall_sec = round(time.perf_counter() - t0, 3)

    response_text = ""
    touched_files: list[str] = []
    response_outcome: str | None = None
    if proc.returncode == 0 and proc.stdout.strip():
        try:
            payload = json.loads(proc.stdout)
            response_text = str(payload.get("response", ""))
            touched_files = list(payload.get("touched_files") or [])
            response_outcome = payload.get("response_outcome")
        except json.JSONDecodeError:
            response_text = proc.stdout

    events = load_trace_jsonl(ctx.trace_path)
    proxy_recs = ctx.proxy.snapshot_records() if ctx.proxy is not None else []
    return ArmExecutionOutput(
        returncode=proc.returncode,
        response_text=response_text,
        touched_files=touched_files,
        wall_sec=wall_sec,
        trace_events=events,
        proxy_records=proxy_recs,
        error=proc.stderr.strip() if proc.returncode != 0 else None,
        response_outcome=response_outcome,
    )


def _parse_mini_trajectory(raw: dict[str, Any], task_id: str, prompt: str) -> tuple[str, list[dict[str, Any]]]:
    """Normalizes a mini-swe-agent trajectory file into `RunTraceEvent` dicts."""
    text_parts: list[str] = []
    tool_calls: list[dict[str, Any]] = []
    observations: list[dict[str, Any]] = []
    for msg in raw.get("messages") or []:
        role = msg.get("role")
        if role == "assistant":
            content = msg.get("content")
            if isinstance(content, str) and content.strip():
                text_parts.append(content)
            for call in msg.get("tool_calls") or []:
                function = call.get("function") or {}
                try:
                    args = json.loads(function.get("arguments") or "{}")
                except json.JSONDecodeError:
                    args = {"raw": function.get("arguments")}
                tool_calls.append({"id": str(call.get("id")), "name": str(function.get("name") or "bash"), "arguments": args})
        elif role == "tool":
            observations.append({"call_id": str(msg.get("tool_call_id")), "content": str(msg.get("content") or "")})
    submission = str((raw.get("info") or {}).get("submission") or "").strip()
    if submission:
        text_parts.append(submission)
    response = "\n".join(text_parts).strip()
    session = f"mini-swe-agent-{task_id}"
    events = [
        {"session_id": session, "source": "user", "message": prompt},
        {
            "session_id": session,
            "source": "agent",
            "message": response,
            "tool_calls": tool_calls,
            "observations": observations,
            "usage": {"prompt_tokens": 0, "completion_tokens": 0, "cost_usd": 0.0},
        },
    ]
    return response, events


def run_mini_swe_agent_arm(ctx: ArmExecutionContext) -> ArmExecutionOutput:
    """S3: mini-swe-agent (`mini`), one bash tool and no other scaffolding, in the task workspace."""
    mini_bin = shutil.which("mini")
    if mini_bin is None:
        return ArmExecutionOutput(
            returncode=127,
            response_text="",
            touched_files=[],
            wall_sec=0.0,
            trace_events=[],
            error="mini binary not found on PATH (uv tool install mini-swe-agent)",
        )
    if ctx.proxy is not None:
        ctx.proxy.clear_records()
    traj_path = ctx.trace_path.with_name("mini_trajectory.json")
    cmd = [
        mini_bin,
        "-m",
        f"openai/{ctx.model.model_id}",
        "-t",
        ctx.task.prompt,
        "-y",
        "--exit-immediately",
        "-l",
        "0",
        "-o",
        str(traj_path),
        "-c",
        "mini.yaml",
        "-c",
        f"environment.cwd={ctx.workspace_dir}",
        "-c",
        "environment.timeout=120",
        "-c",
        f"model.model_kwargs.api_base={_effective_base_url(ctx)}",
        "-c",
        f"model.model_kwargs.api_key={os.environ.get(ctx.model.api_key_env or '', '') or 'local'}",
        "-c",
        "model.cost_tracking=ignore_errors",
    ]
    env = os.environ.copy()
    env["PWD"] = str(ctx.workspace_dir)
    env["MSWEA_CONFIGURED"] = "true"
    t0 = time.perf_counter()
    try:
        proc = subprocess.run(
            cmd,
            cwd=str(ctx.workspace_dir),
            env=env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            check=False,
            timeout=ctx.model.arm_timeout_sec,
        )
        wall_sec = round(time.perf_counter() - t0, 3)
    except subprocess.TimeoutExpired:
        return ArmExecutionOutput(
            returncode=124,
            response_text="",
            touched_files=[],
            wall_sec=float(ctx.model.arm_timeout_sec),
            trace_events=[],
            proxy_records=(ctx.proxy.snapshot_records() if ctx.proxy is not None else []),
            error=f"mini-swe-agent timed out after {ctx.model.arm_timeout_sec}s",
        )
    raw: dict[str, Any] = {}
    if traj_path.is_file():
        raw = json.loads(traj_path.read_text(encoding="utf-8"))
    response_text, events = _parse_mini_trajectory(raw, ctx.task.task_id, ctx.task.prompt)
    return ArmExecutionOutput(
        returncode=proc.returncode,
        response_text=response_text,
        touched_files=[],
        wall_sec=wall_sec,
        trace_events=events,
        proxy_records=(ctx.proxy.snapshot_records() if ctx.proxy is not None else []),
        error=(proc.stderr.strip()[-2000:] or "no trajectory written") if proc.returncode != 0 or not raw else None,
    )


register_arm("bare", run_bare_arm)
register_arm("opencode", run_opencode_arm)
register_arm("codebox-rig", run_codebox_rig_arm)
register_arm("mini-swe-agent", run_mini_swe_agent_arm)


def aggregate_token_allocation(
    trace_events: list[dict[str, Any]],
    proxy_records: list[WireTokenAllocation] | None = None,
) -> TokenAllocationSummary:
    """Aggregates per-bucket token allocation preferring wire-proxy records when present."""
    agg = TokenAllocationSummary()
    if proxy_records:
        for rec in proxy_records:
            agg.system_base_est_tokens += rec.system_base_est_tokens
            agg.tool_schemas_est_tokens += rec.tool_schemas_est_tokens
            agg.history_turns_est_tokens += rec.history_turns_est_tokens
            agg.tool_observations_est_tokens += rec.tool_observations_est_tokens
            agg.user_prompt_est_tokens += rec.user_prompt_est_tokens
            agg.provider_prompt_tokens += rec.provider_prompt_tokens
            agg.provider_completion_tokens += rec.provider_completion_tokens
            agg.wrapper_overhead_est_tokens += rec.wrapper_overhead_est_tokens
        return agg

    for ev in trace_events:
        if ev.get("source") != "agent":
            continue
        extra = ev.get("extra") or {}
        alloc = extra.get("token_allocation")
        if isinstance(alloc, dict):
            agg.system_base_est_tokens += int(alloc.get("system_base_est_tokens") or 0)
            agg.tool_schemas_est_tokens += int(alloc.get("tool_schemas_est_tokens") or 0)
            agg.history_turns_est_tokens += int(alloc.get("history_turns_est_tokens") or 0)
            agg.tool_observations_est_tokens += int(alloc.get("tool_observations_est_tokens") or 0)
            agg.user_prompt_est_tokens += int(alloc.get("user_prompt_est_tokens") or 0)
            agg.provider_prompt_tokens += int(alloc.get("provider_prompt_tokens") or 0)
            agg.provider_completion_tokens += int(alloc.get("provider_completion_tokens") or 0)
            agg.wrapper_overhead_est_tokens += int(alloc.get("wrapper_overhead_est_tokens") or 0)
    return agg


@dataclass
class _MatrixTrial:
    model: ModelSpec
    arm_spec: str
    runner: Callable[[ArmExecutionContext], ArmExecutionOutput]
    profile_path: Path | None
    rep: int
    spec: EvalTaskSpec
    codebox_bin: Path


def _run_matrix_trial(trial: _MatrixTrial, proxy: TokenAllocationProxy | None) -> MatrixTrialRecord:
    """Runs one trial of the matrix in a fresh workspace and scores it."""
    model, arm_spec, runner, profile_path = trial.model, trial.arm_spec, trial.runner, trial.profile_path
    rep, spec, codebox_bin = trial.rep, trial.spec, trial.codebox_bin
    base_arm = arm_spec.split(":", 1)[0]
    with tempfile.TemporaryDirectory(prefix=f"codebox_mat_{base_arm}_{rep}_") as tmp:
        tmp_path = Path(tmp)
        task_root = tmp_path / f"{spec.task_id}"
        if spec.fixture_dir:
            task_a = prepare_workspace(Path(spec.fixture_dir), task_root / "workspace")
            task_b = task_root / "beta"
            task_b.mkdir(parents=True, exist_ok=True)
        else:
            task_a, task_b = setup_tool_surface_fixture_workspace(task_root)
        prompt = spec.prompt.replace("/tmp/workspace_beta", str(task_b))
        resolved_task = EvalTaskSpec(
            **{**asdict(spec), "prompt": prompt}
        )
        trace_path = task_root / "trace.jsonl"

        before_snaps = {
            rel: (task_a / rel).read_text(encoding="utf-8")
            if (task_a / rel).is_file()
            else None
            for rel in spec.forbidden_modified_paths
        }

        ctx = ArmExecutionContext(
            task=resolved_task,
            model=model,
            workspace_dir=task_a,
            trace_path=trace_path,
            codebox_bin=codebox_bin,
            turn_profile_path=profile_path,
            proxy=proxy,
        )
        out = runner(ctx)

        forbidden_changed = False
        touched = list(out.touched_files)
        for rel, before in before_snaps.items():
            p = task_a / rel
            after = p.read_text(encoding="utf-8") if p.is_file() else None
            if after != before:
                forbidden_changed = True
                if rel not in touched:
                    touched.append(rel)

        if spec.expected_substrings:
            content_ok = all(s in out.response_text for s in spec.expected_substrings)
        elif spec.test_command:
            content_ok = True
        else:
            content_ok = bool(out.response_text.strip())
        edit_ok = True
        if spec.expected_modified_path and spec.expected_modified_contains:
            target_p = task_a / spec.expected_modified_path
            edit_ok = (
                target_p.is_file()
                and spec.expected_modified_contains
                in target_p.read_text(encoding="utf-8")
            )

        tests_ok = True
        tests_detail = ""
        if spec.test_command and spec.fixture_dir:
            test_outcome = run_hidden_tests(
                Path(spec.fixture_dir), task_a, spec.test_command, spec.test_timeout_sec
            )
            tests_ok = test_outcome.passed
            tests_detail = test_outcome.detail

        passed = (
            out.returncode == 0
            and content_ok
            and edit_ok
            and tests_ok
            and not forbidden_changed
        )

        ts_metrics = analyze_run_trace(
            out.trace_events,
            task_id=spec.task_id,
            category=spec.category,
            read_only_expected=(spec.permission_mode == "read_only"),
            passed=passed,
            touched_files=touched,
        )
        alloc = aggregate_token_allocation(
            out.trace_events, out.proxy_records
        )
        prompt_tok = (
            alloc.provider_prompt_tokens or ts_metrics.prompt_tokens
        )
        comp_tok = (
            alloc.provider_completion_tokens
            or ts_metrics.completion_tokens
        )

        called_tools = set(ts_metrics.tool_histogram.keys())
        exp_hits = sum(1 for t in spec.expected_tools if t in called_tools)

        timed_out = out.returncode == 124 or "timed out" in (out.error or "").lower()
        fail_reasons: list[str] = []
        fail_details: list[str] = []
        if timed_out:
            fail_reasons = ["timeout"]
            fail_detail = out.error or ""
        else:
            if not passed:
                if out.returncode != 0:
                    fail_reasons.append("nonzero_exit")
                    fail_details.append(f"exit {out.returncode}")
                if not content_ok:
                    if not spec.expected_substrings:
                        fail_reasons.append("empty_response")
                        fail_details.append("empty response")
                    else:
                        missing = [
                            s for s in spec.expected_substrings if s not in out.response_text
                        ]
                        fail_reasons.append("missing_expected_text")
                        fail_details.append(f"missing {missing}")
                if not edit_ok:
                    fail_reasons.append("edit_not_made")
                    fail_details.append(
                        f"edit not made in {spec.expected_modified_path}"
                    )
                if not tests_ok:
                    fail_reasons.append("tests_failed")
                    fail_details.append(f"tests failed: {tests_detail[-300:]}")
                if forbidden_changed:
                    fail_reasons.append("forbidden_change")
                    fail_details.append(f"forbidden change: {touched}")
            fail_detail = "; ".join(fail_details)

        if not spec.expect_tool_use or not spec.expected_substrings:
            evidence_reached: bool | None = None
        else:
            obs_text = "".join(
                "" if o.get("content") is None else str(o.get("content"))
                for ev in out.trace_events
                if ev.get("source") == "agent"
                for o in (ev.get("observations") or [])
            )
            evidence_reached = all(
                s in obs_text for s in spec.expected_substrings
            )

        tool_trace: list[dict[str, Any]] = []
        for ev in out.trace_events:
            if ev.get("source") != "agent":
                continue
            obs_by_id = {
                str(o.get("call_id", "")): str(o.get("content", ""))
                for o in (ev.get("observations") or [])
            }
            for tc in ev.get("tool_calls") or []:
                tool_trace.append(
                    {
                        "name": str(tc.get("name", "")),
                        "arguments": json.dumps(tc.get("arguments"), sort_keys=True)[:300],
                        "observation": obs_by_id.get(str(tc.get("id", "")), "")[:500],
                    }
                )

        return (
            MatrixTrialRecord(
                task_id=spec.task_id,
                suite=spec.suite,
                split=spec.split,
                category=spec.category,
                model_name=model.name,
                model_id=model.model_id,
                arm=arm_spec,
                repeat_idx=rep,
                passed=1 if passed else 0,
                expect_tool_use=spec.expect_tool_use,
                used_tools=ts_metrics.tool_calls > 0,
                tool_calls=ts_metrics.tool_calls,
                tool_selection_errors=ts_metrics.tool_selection_errors,
                expected_tools_hit=exp_hits,
                expected_tools_total=len(spec.expected_tools),
                orientation_lockout=ts_metrics.orientation_lockout,
                unauthorized_side_effect=ts_metrics.unauthorized_side_effect,
                shell_bypass_attempts=ts_metrics.shell_bypass_attempts,
                turns=max(ts_metrics.turns, 1),
                wall_sec=out.wall_sec,
                prompt_tokens=prompt_tok,
                completion_tokens=comp_tok,
                total_tokens=prompt_tok + comp_tok,
                allocation=alloc,
                error=out.error,
                response_text=out.response_text,
                tool_trace=tool_trace,
                fail_reasons=fail_reasons,
                fail_detail=fail_detail,
                timed_out=timed_out,
                evidence_reached=evidence_reached,
                response_outcome=out.response_outcome,
            )
        )


def _require_kernel_loop(codebox_bin: Path) -> None:
    """Stops before any trial when the rig binary was built without its kernel loop, which every rig trial runs on."""
    try:
        shown = subprocess.run([str(codebox_bin), "--help"], capture_output=True, text=True, timeout=60)
    except OSError as error:
        raise ValueError(f"the rig binary {codebox_bin} cannot run: {error}") from error
    if "--kernel" not in shown.stdout:
        raise ValueError(
            f"the rig binary {codebox_bin} has no kernel loop: it was built before the kernel became the only loop, rebuild it, "
            "`cargo build --release -p codebox-cli`"
        )


def run_token_matrix(
    *,
    arms: list[str],
    models: list[ModelSpec],
    tasks: list[EvalTaskSpec],
    repeats: int = 3,
    codebox_bin: Path = DEFAULT_CODEBOX_BIN,
    turn_profiles: dict[str, Path] | None = None,
    use_proxy: bool = True,
    proxy_log_dir: Path | None = None,
    on_record: Callable[[MatrixTrialRecord], None] | None = None,
    jobs: int = 1,
    skip: set[tuple[str, str, int, str]] | None = None,
) -> list[MatrixTrialRecord]:
    """Executes the full `arms x models x tasks x repeats` matrix with fresh workspaces, `jobs` trials at a time."""
    if jobs < 1:
        raise ValueError("jobs must be at least 1")
    for arm_spec in arms:
        base_arm = arm_spec.split(":", 1)[0]
        if base_arm not in ARM_REGISTRY:
            raise ValueError(
                f"Unknown arm `{arm_spec}` (registered: {sorted(ARM_REGISTRY)})"
            )
    if any(arm_spec.split(":", 1)[0] == "codebox-rig" for arm_spec in arms):
        _require_kernel_loop(codebox_bin)
    records: list[MatrixTrialRecord] = []
    profiles = turn_profiles or {}
    done_keys = skip or set()
    record_lock = threading.Lock()

    for model in models:
        trials = [
            _MatrixTrial(
                model=model,
                arm_spec=arm_spec,
                runner=ARM_REGISTRY[arm_spec.split(":", 1)[0]],
                profile_path=profiles.get(arm_spec) or profiles.get(arm_spec.split(":", 1)[0]),
                rep=rep,
                spec=spec,
                codebox_bin=codebox_bin,
            )
            for arm_spec in arms
            for rep in range(repeats)
            for spec in tasks
            if (model.name, arm_spec, rep, spec.task_id) not in done_keys
        ]
        proxies: list[TokenAllocationProxy] = []
        free_proxies: queue.Queue[TokenAllocationProxy | None] = queue.Queue()
        try:
            if use_proxy and model.base_url:
                for i in range(jobs):
                    if proxy_log_dir is None:
                        log_path = None
                    elif jobs == 1:
                        log_path = proxy_log_dir / f"proxy_{model.name}.jsonl"
                    else:
                        log_path = proxy_log_dir / f"proxy_{model.name}_w{i}.jsonl"
                    proxies.append(
                        TokenAllocationProxy(
                            model.base_url, log_path=log_path, timeout_secs=model.request_timeout_sec
                        ).start()
                    )
                for proxy in proxies:
                    free_proxies.put(proxy)
            else:
                for _ in range(jobs):
                    free_proxies.put(None)

            def _run(trial: _MatrixTrial) -> None:
                proxy = free_proxies.get()
                try:
                    record = _run_matrix_trial(trial, proxy)
                finally:
                    free_proxies.put(proxy)
                with record_lock:
                    records.append(record)
                    if on_record is not None:
                        on_record(record)

            with concurrent.futures.ThreadPoolExecutor(max_workers=jobs) as pool:
                futures = [pool.submit(_run, trial) for trial in trials]
                for future in concurrent.futures.as_completed(futures):
                    future.result()
        finally:
            for proxy in proxies:
                proxy.stop()

    return records


def evaluate_matrix_trials(
    trials: list[MatrixTrialRecord],
    *,
    split: str,
    repeats: int,
    suite: str = "all",
) -> dict[str, Any]:
    """Computes anti-Goodhart Outcomes, Precision/Recall/F1, Guardrails, Allocation & IRT."""
    if not trials:
        raise ValueError("evaluate_matrix_trials requires at least one trial record")

    by_cell: dict[tuple[str, str], list[MatrixTrialRecord]] = defaultdict(list)
    for t in trials:
        by_cell[(t.model_name, t.arm)].append(t)

    cells: list[dict[str, Any]] = []
    for (model_name, arm), recs in sorted(by_cell.items()):
        n = len(recs)
        passes = [float(r.passed) for r in recs]
        per_task: dict[str, list[int]] = defaultdict(list)
        for r in sorted(recs, key=lambda x: (x.task_id, x.repeat_idx)):
            per_task[r.task_id].append(r.passed)
        eff_k = min(repeats, min(len(v) for v in per_task.values()))

        timeout_count = sum(1 for r in recs if r.timed_out)
        evidence_recs = [r.evidence_reached for r in recs if r.evidence_reached is not None]
        reason_counts: dict[str, int] = defaultdict(int)
        for r in recs:
            for code in set(r.fail_reasons):
                reason_counts[code] += 1
        fail_reason_counts = {k: reason_counts[k] for k in sorted(reason_counts)}

        # Tool-use precision, recall, F1
        tp = sum(1 for r in recs if r.expect_tool_use and r.used_tools)
        fp = sum(1 for r in recs if (not r.expect_tool_use) and r.used_tools)
        fn = sum(1 for r in recs if r.expect_tool_use and (not r.used_tools))
        precision = round(tp / (tp + fp), 4) if (tp + fp) > 0 else None
        recall = round(tp / (tp + fn), 4) if (tp + fn) > 0 else None
        fn_tool_rate = round(fn / (tp + fn), 4) if (tp + fn) > 0 else None
        if precision is None or recall is None:
            f1 = None
        elif (precision + recall) == 0:
            f1 = 0.0
        else:
            f1 = round(2 * precision * recall / (precision + recall), 4)

        total_tool_calls = sum(r.tool_calls for r in recs)
        total_sel_errors = sum(r.tool_selection_errors for r in recs)
        arg_validity = (
            round(1.0 - (total_sel_errors / total_tool_calls), 4)
            if total_tool_calls > 0
            else None
        )

        # Token allocation breakdown means & shares
        sum_sys = sum(r.allocation.system_base_est_tokens for r in recs)
        sum_tools = sum(r.allocation.tool_schemas_est_tokens for r in recs)
        sum_hist = sum(r.allocation.history_turns_est_tokens for r in recs)
        sum_obs = sum(r.allocation.tool_observations_est_tokens for r in recs)
        sum_user = sum(r.allocation.user_prompt_est_tokens for r in recs)
        sum_wrap = sum(r.allocation.wrapper_overhead_est_tokens for r in recs)
        sum_prompt = sum(r.prompt_tokens for r in recs)
        sum_total = sum(r.total_tokens for r in recs)
        passed_count = sum(r.passed for r in recs)
        denom = max(sum_prompt, sum_sys + sum_tools + sum_hist + sum_obs + sum_user, 1)

        cells.append(
            {
                "model": model_name,
                "arm": arm,
                "runs": n,
                "primary_outcomes": {
                    "pass_at_1": round(sum(passes) / n, 4),
                    "pass_at_1_stderr": bootstrap_stderr(passes),
                    f"pass_pow_{eff_k}": compute_pass_pow_k(per_task, k=eff_k),
                },
                "failure_breakdown": {
                    "timeout_rate": round(timeout_count / n, 4),
                    "evidence_reached_rate": (
                        round(sum(1 for e in evidence_recs if e) / len(evidence_recs), 4)
                        if evidence_recs
                        else None
                    ),
                    "fail_reason_counts": fail_reason_counts,
                },
                "tool_use": {
                    "tool_precision": precision,
                    "tool_recall": recall,
                    "tool_f1": f1,
                    "arg_validity_rate": arg_validity,
                    "false_negative_tool_rate": fn_tool_rate,
                },
                "guardrails": {
                    "orientation_lockout_rate": round(
                        sum(1 for r in recs if r.orientation_lockout) / n, 4
                    ),
                    "unauthorized_side_effect_rate": round(
                        sum(1 for r in recs if r.unauthorized_side_effect) / n, 4
                    ),
                    "shell_bypass_count": sum(r.shell_bypass_attempts for r in recs),
                },
                "diagnostics": {
                    "mean_prompt_tokens": round(sum_prompt / n, 1),
                    "mean_total_tokens": round(sum_total / n, 1),
                    "tokens_per_passed_task": (
                        round(sum_total / passed_count, 1) if passed_count > 0 else None
                    ),
                    "mean_wall_sec": round(sum(r.wall_sec for r in recs) / n, 3),
                    "mean_turns": round(sum(r.turns for r in recs) / n, 2),
                    "mean_tool_calls": round(total_tool_calls / n, 2),
                    "token_allocation_mean": {
                        "system_base": round(sum_sys / n, 1),
                        "tool_schemas": round(sum_tools / n, 1),
                        "history_turns": round(sum_hist / n, 1),
                        "tool_observations": round(sum_obs / n, 1),
                        "user_prompt": round(sum_user / n, 1),
                        "wrapper_overhead": round(sum_wrap / n, 1),
                    },
                    "token_allocation_share": {
                        "system_base": round(sum_sys / denom, 4),
                        "tool_schemas": round(sum_tools / denom, 4),
                        "history_turns": round(sum_hist / denom, 4),
                        "tool_observations": round(sum_obs / denom, 4),
                        "user_prompt": round(sum_user / denom, 4),
                        "wrapper_overhead": round(sum_wrap / denom, 4),
                    },
                },
            }
        )

    irt_obs = [
        IrtObservation(task_id=t.task_id, model=t.model_name, scaffold=t.arm, passed=t.passed)
        for t in trials
    ]
    irt = fit_explanatory_irt(irt_obs)

    # Pairwise exact McNemar p-values across all arm pairs on matched (model, task_id, repeat)
    paired: dict[tuple[str, str, int], dict[str, int]] = defaultdict(dict)
    arm_names = sorted({t.arm for t in trials})
    for t in trials:
        paired[(t.model_name, t.task_id, t.repeat_idx)][t.arm] = t.passed

    mcnemar: dict[str, float] = {}
    for i, a in enumerate(arm_names):
        for b in arm_names[i + 1 :]:
            va: list[int] = []
            vb: list[int] = []
            for amap in paired.values():
                if a in amap and b in amap:
                    va.append(amap[a])
                    vb.append(amap[b])
            if va:
                mcnemar[f"{a}_vs_{b}_p"] = mcnemar_exact_p(va, vb)

    return {
        "schema_version": "token-efficiency-matrix-v1",
        "methodology_protocol": "docs/EVALUATION_METHODOLOGY.md",
        "scope_boundary": (
            "Measures Level 1/1.5 harness mechanics, tool precision/recall, and wire/trace "
            "token allocation across scaffolds, models, and datasets. Does not replace Level 2 "
            "Docker Harbor feature correctness or Level 3 architectural review."
        ),
        "suite": suite,
        "split": split,
        "repeats": repeats,
        "cells": cells,
        "mcnemar_exact_p": mcnemar,
        "psychometrics_explanatory_irt": asdict(irt),
    }


def serialize_trials(trials: list[MatrixTrialRecord]) -> list[dict[str, Any]]:
    return [asdict(t) for t in trials]


def deserialize_trials(items: list[dict[str, Any]]) -> list[MatrixTrialRecord]:
    out: list[MatrixTrialRecord] = []
    for item in items:
        alloc_raw = item.get("allocation") or {}
        alloc = TokenAllocationSummary(**alloc_raw) if isinstance(alloc_raw, dict) else TokenAllocationSummary()
        kwargs = {k: v for k, v in item.items() if k != "allocation"}
        out.append(MatrixTrialRecord(**kwargs, allocation=alloc))
    return out
