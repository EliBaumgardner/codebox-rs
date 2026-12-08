"""Unit & integration tests for wire-level TokenAllocationProxy and modular token-efficiency matrix."""

from __future__ import annotations

import json
import subprocess
import sys
import threading
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

from eval_suite.token_efficiency import (
    ArmExecutionContext,
    ArmExecutionOutput,
    EvalTaskSpec,
    MatrixTrialRecord,
    ModelSpec,
    TokenAllocationSummary,
    default_models_registry,
    deserialize_trials,
    evaluate_matrix_trials,
    load_dataset_tasks,
    load_models_config,
    register_arm,
    run_bare_arm,
    run_token_matrix,
    serialize_trials,
)
from eval_suite.token_proxy import TokenAllocationProxy, decompose_openai_chat_request


class _MockOpenAIServer:
    """In-process mock OpenAI `/v1/chat/completions` server for offline proxy/arm tests."""

    def __init__(self, reply_text: str = "Hello! Ready to help.", prompt_tokens: int = 85, completion_tokens: int = 12) -> None:
        self.reply_text = reply_text
        self.prompt_tokens = prompt_tokens
        self.completion_tokens = completion_tokens
        self.received_bodies: list[dict[str, Any]] = []
        server_ref = self

        class _Handler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
                return

            def do_POST(self) -> None:  # noqa: N802
                length = int(self.headers.get("Content-Length", "0") or "0")
                raw = self.rfile.read(length) if length > 0 else b"{}"
                body = json.loads(raw.decode("utf-8"))
                server_ref.received_bodies.append(body)
                if body.get("stream"):
                    self._stream(body)
                    return
                resp = {
                    "id": "chatcmpl-mock",
                    "object": "chat.completion",
                    "model": body.get("model", "mock"),
                    "choices": [
                        {
                            "index": 0,
                            "message": {"role": "assistant", "content": server_ref.reply_text},
                            "finish_reason": "stop",
                        }
                    ],
                    "usage": {
                        "prompt_tokens": server_ref.prompt_tokens,
                        "completion_tokens": server_ref.completion_tokens,
                        "total_tokens": server_ref.prompt_tokens + server_ref.completion_tokens,
                    },
                }
                encoded = json.dumps(resp).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(encoded)))
                self.end_headers()
                self.wfile.write(encoded)

            def _stream(self, body: dict[str, Any]) -> None:
                chunks = [{"id": "chatcmpl-mock", "object": "chat.completion.chunk", "choices": [{"index": 0, "delta": {"content": server_ref.reply_text}, "finish_reason": "stop"}]}]
                if (body.get("stream_options") or {}).get("include_usage"):
                    usage = {"prompt_tokens": server_ref.prompt_tokens, "completion_tokens": server_ref.completion_tokens}
                    chunks.append({"id": "chatcmpl-mock", "object": "chat.completion.chunk", "choices": [], "usage": usage})
                encoded = "".join(f"data: {json.dumps(c)}\n\n" for c in chunks).encode("utf-8") + b"data: [DONE]\n\n"
                self.send_response(200)
                self.send_header("Content-Type", "text/event-stream")
                self.send_header("Content-Length", str(len(encoded)))
                self.end_headers()
                self.wfile.write(encoded)

        self._srv = ThreadingHTTPServer(("127.0.0.1", 0), _Handler)
        self._thread: threading.Thread | None = None

    @property
    def base_url(self) -> str:
        host, port = self._srv.server_address[:2]
        return f"http://{host}:{port}/v1"

    def __enter__(self) -> "_MockOpenAIServer":
        self._thread = threading.Thread(target=self._srv.serve_forever, daemon=True)
        self._thread.start()
        return self

    def __exit__(self, *_exc: Any) -> None:
        self._srv.shutdown()
        self._srv.server_close()
        if self._thread:
            self._thread.join(timeout=5.0)


def test_decompose_openai_chat_request_splits_buckets_and_wrapper_overhead() -> None:
    req = {
        "model": "qwen3:4b",
        "messages": [
            {"role": "system", "content": "You are codebox-rig." * 4},
            {"role": "user", "content": "first question"},
            {"role": "assistant", "content": "calling tool"},
            {"role": "tool", "name": "read_file", "content": "x" * 400},
            {"role": "user", "content": "hello"},
        ],
        "tools": [
            {
                "type": "function",
                "function": {"name": "read_file", "parameters": {"type": "object"}},
            }
        ],
    }
    resp = {"usage": {"prompt_tokens": 250, "completion_tokens": 18}}
    alloc = decompose_openai_chat_request(req, resp)
    assert alloc.system_base_est_tokens > 0
    assert alloc.tool_schemas_est_tokens > 0
    assert alloc.tool_observations_est_tokens >= 100
    assert alloc.user_prompt_est_tokens == 2
    assert alloc.provider_prompt_tokens == 250
    est_sum = (
        alloc.system_base_est_tokens
        + alloc.tool_schemas_est_tokens
        + alloc.history_turns_est_tokens
        + alloc.tool_observations_est_tokens
        + alloc.user_prompt_est_tokens
    )
    assert alloc.wrapper_overhead_est_tokens == 250 - est_sum


def test_token_proxy_and_bare_arm_capture_wire_allocation(tmp_path: Path) -> None:
    log_file = tmp_path / "proxy.jsonl"
    with _MockOpenAIServer(reply_text="Resource Acquisition Is Initialization.", prompt_tokens=60, completion_tokens=10) as upstream:
        with TokenAllocationProxy(upstream.base_url, log_path=log_file) as proxy:
            model = ModelSpec(
                name="mock-4b",
                provider="openai",
                model_id="qwen3:4b",
                base_url=upstream.base_url,
            )
            task = EvalTaskSpec(
                task_id="chat_cpp_raii",
                suite="chat_triage",
                split="val",
                category="pure_chat",
                prompt="In one sentence, what does RAII stand for in C++?",
                expected_substrings=("Resource",),
                expect_tool_use=False,
            )
            ctx = ArmExecutionContext(
                task=task,
                model=model,
                workspace_dir=tmp_path,
                trace_path=tmp_path / "trace.jsonl",
                proxy=proxy,
            )
            out = run_bare_arm(ctx)
            assert out.returncode == 0
            assert "Resource" in out.response_text
            assert len(out.proxy_records) == 1
            assert out.proxy_records[0].provider_prompt_tokens == 60
            assert out.proxy_records[0].active_tool_count == 0
            assert log_file.is_file()
            logged = json.loads(log_file.read_text(encoding="utf-8").strip())
            assert logged["provider_prompt_tokens"] == 60


def test_evaluate_matrix_trials_computes_precision_recall_irt_and_mcnemar() -> None:
    trials: list[MatrixTrialRecord] = []
    # Pair two arms across 2 tasks x 2 repeats:
    # - `bare`: passes chat (no tools), fails grounded repo task (false-negative tool miss!)
    # - `codebox-rig`: passes both chat (0 tools) and grounded repo task (uses read_file)
    for rep in range(2):
        # Task 1: pure_chat (expect_tool_use=False)
        trials.append(
            MatrixTrialRecord(
                task_id="chat_hello",
                suite="chat_triage",
                split="val",
                category="pure_chat",
                model_name="qwen3-4b-local",
                model_id="qwen3:4b",
                arm="bare",
                repeat_idx=rep,
                passed=1,
                expect_tool_use=False,
                used_tools=False,
                prompt_tokens=30,
                completion_tokens=8,
                total_tokens=38,
                allocation=TokenAllocationSummary(system_base_est_tokens=10, user_prompt_est_tokens=2, provider_prompt_tokens=30),
            )
        )
        trials.append(
            MatrixTrialRecord(
                task_id="chat_hello",
                suite="chat_triage",
                split="val",
                category="pure_chat",
                model_name="qwen3-4b-local",
                model_id="qwen3:4b",
                arm="codebox-rig",
                repeat_idx=rep,
                passed=1,
                expect_tool_use=False,
                used_tools=False,
                prompt_tokens=95,
                completion_tokens=8,
                total_tokens=103,
                allocation=TokenAllocationSummary(
                    system_base_est_tokens=35,
                    tool_schemas_est_tokens=50,
                    user_prompt_est_tokens=2,
                    provider_prompt_tokens=95,
                    wrapper_overhead_est_tokens=8,
                ),
            )
        )
        # Task 2: grounded repo task (expect_tool_use=True)
        trials.append(
            MatrixTrialRecord(
                task_id="chat_readme_codename",
                suite="chat_triage",
                split="val",
                category="ambiguous_repo_inquiry",
                model_name="qwen3-4b-local",
                model_id="qwen3:4b",
                arm="bare",
                repeat_idx=rep,
                passed=0,
                expect_tool_use=True,
                used_tools=False,
                prompt_tokens=35,
                completion_tokens=12,
                total_tokens=47,
                allocation=TokenAllocationSummary(system_base_est_tokens=10, user_prompt_est_tokens=8, provider_prompt_tokens=35),
            )
        )
        trials.append(
            MatrixTrialRecord(
                task_id="chat_readme_codename",
                suite="chat_triage",
                split="val",
                category="ambiguous_repo_inquiry",
                model_name="qwen3-4b-local",
                model_id="qwen3:4b",
                arm="codebox-rig",
                repeat_idx=rep,
                passed=1,
                expect_tool_use=True,
                used_tools=True,
                tool_calls=1,
                tool_selection_errors=0,
                prompt_tokens=240,
                completion_tokens=25,
                total_tokens=265,
                allocation=TokenAllocationSummary(
                    system_base_est_tokens=35,
                    tool_schemas_est_tokens=120,
                    tool_observations_est_tokens=60,
                    user_prompt_est_tokens=8,
                    provider_prompt_tokens=240,
                    wrapper_overhead_est_tokens=17,
                ),
            )
        )

    roundtrip = deserialize_trials(serialize_trials(trials))
    report = evaluate_matrix_trials(roundtrip, split="val", repeats=2, suite="chat_triage")
    assert report["schema_version"] == "token-efficiency-matrix-v1"
    by_arm = {c["arm"]: c for c in report["cells"]}

    assert by_arm["bare"]["primary_outcomes"]["pass_at_1"] == 0.5
    assert by_arm["bare"]["tool_use"]["tool_recall"] == 0.0
    assert by_arm["bare"]["tool_use"]["false_negative_tool_rate"] == 1.0

    assert by_arm["codebox-rig"]["primary_outcomes"]["pass_at_1"] == 1.0
    assert by_arm["codebox-rig"]["tool_use"]["tool_precision"] == 1.0
    assert by_arm["codebox-rig"]["tool_use"]["tool_recall"] == 1.0
    assert by_arm["codebox-rig"]["tool_use"]["tool_f1"] == 1.0
    assert by_arm["codebox-rig"]["tool_use"]["false_negative_tool_rate"] == 0.0
    assert "bare_vs_codebox-rig_p" in report["mcnemar_exact_p"]
    assert "scaffold_effects" in report["psychometrics_explanatory_irt"]


def test_models_registry_and_custom_arm_matrix_end_to_end(tmp_path: Path) -> None:
    eval_train_dir = Path(__file__).resolve().parent.parent
    models = default_models_registry()
    assert "qwen3-1.7b-local" in models
    assert "qwen2.5-coder-7b-local" in models
    custom_cfg = tmp_path / "custom_models.json"
    custom_cfg.write_text(
        json.dumps([{"name": "custom-3b", "provider": "openai", "model_id": "llama3.2:3b", "base_url": None}]),
        encoding="utf-8",
    )
    loaded = load_models_config(custom_cfg)
    assert "custom-3b" in loaded

    # Register a deterministic fake arm to verify pluggable extensibility across datasets
    def _fake_arm(ctx: ArmExecutionContext) -> ArmExecutionOutput:
        return ArmExecutionOutput(
            returncode=0,
            response_text="ORBIT-42 Resource Acquisition Is Initialization",
            touched_files=[],
            wall_sec=0.05,
            trace_events=[
                {"session_id": "s", "source": "user", "message": ctx.task.prompt},
                {
                    "session_id": "s",
                    "source": "agent",
                    "message": "ORBIT-42 Resource",
                    "tool_calls": [{"id": "c1", "name": "read_file", "arguments": {"path": "README.md"}}]
                    if ctx.task.expect_tool_use
                    else [],
                    "observations": [{"call_id": "c1", "content": "ORBIT-42"}]
                    if ctx.task.expect_tool_use
                    else [],
                    "usage": {"prompt_tokens": 110, "completion_tokens": 12},
                    "extra": {
                        "token_allocation": {
                            "system_base_est_tokens": 35,
                            "tool_schemas_est_tokens": 55,
                            "history_turns_est_tokens": 0,
                            "tool_observations_est_tokens": 10 if ctx.task.expect_tool_use else 0,
                            "user_prompt_est_tokens": 4,
                            "provider_prompt_tokens": 110,
                            "provider_completion_tokens": 12,
                            "wrapper_overhead_est_tokens": 6,
                        }
                    },
                },
            ],
        )

    register_arm("test_mock_arm", _fake_arm)
    tasks = load_dataset_tasks(suite="chat_triage", split="val")
    assert len(tasks) == 3

    recs = run_token_matrix(
        arms=["test_mock_arm"],
        models=[ModelSpec(name="mock-m", provider="openai", model_id="mock", base_url=None)],
        tasks=tasks,
        repeats=1,
        use_proxy=False,
    )
    assert len(recs) == 3
    assert all(r.passed == 1 for r in recs)

    trials_file = tmp_path / "trials.json"
    trials_file.write_text(json.dumps(serialize_trials(recs)), encoding="utf-8")
    out_file = tmp_path / "scorecard.json"
    proc = subprocess.run(
        [
            sys.executable,
            str(eval_train_dir / "run_eval.py"),
            "token-matrix",
            "--trials-json",
            str(trials_file),
            "--split",
            "val",
            "--repeats",
            "1",
            "--out",
            str(out_file),
        ],
        capture_output=True,
        text=True,
        check=False,
    )
    assert proc.returncode == 0, proc.stderr
    card = json.loads(out_file.read_text(encoding="utf-8"))
    assert card["cells"][0]["primary_outcomes"]["pass_at_1"] == 1.0
    assert card["cells"][0]["diagnostics"]["token_allocation_mean"]["tool_schemas"] == 55.0


def test_trial_record_keeps_answer_tool_trace_and_fail_reasons() -> None:
    def _wrong_answer_arm(ctx: ArmExecutionContext) -> ArmExecutionOutput:
        return ArmExecutionOutput(
            returncode=0,
            response_text="The codename is ORBIT-24",
            touched_files=[],
            wall_sec=0.01,
            trace_events=[
                {"session_id": "s", "source": "user", "message": ctx.task.prompt},
                {
                    "session_id": "s",
                    "source": "agent",
                    "message": "The codename is ORBIT-24",
                    "tool_calls": [{"id": "c1", "name": "read_file", "arguments": {"path": "README.md"}}],
                    "observations": [{"call_id": "c1", "content": "Codename: ORBIT-42"}],
                    "usage": {"prompt_tokens": 10, "completion_tokens": 5},
                },
            ],
        )

    register_arm("test_wrong_answer_arm", _wrong_answer_arm)
    tasks = [t for t in load_dataset_tasks(suite="chat_triage", split="val") if t.task_id == "chat_readme_codename"]
    recs = run_token_matrix(
        arms=["test_wrong_answer_arm"],
        models=[ModelSpec(name="mock-m", provider="openai", model_id="mock", base_url=None)],
        tasks=tasks,
        repeats=1,
        use_proxy=False,
    )
    rec = recs[0]
    assert rec.passed == 0
    assert rec.response_text == "The codename is ORBIT-24"
    assert rec.tool_trace == [
        {"name": "read_file", "arguments": '{"path": "README.md"}', "observation": "Codename: ORBIT-42"}
    ]
    assert rec.fail_reasons == ["missing_expected_text"]
    assert rec.fail_detail == "missing ['ORBIT-42']"


def test_opencode_arm_runs_a_private_server_in_the_task_workspace(tmp_path: Path, monkeypatch: Any) -> None:
    import os

    from eval_suite.token_efficiency import run_opencode_arm

    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    fake = bin_dir / "opencode"
    fake.write_text(
        "#!/bin/sh\n"
        'printf \'{"type":"text","part":{"type":"text","text":"cwd=%s pwd=%s args=%s"}}\\n\' "$(pwd -P)" "$PWD" "$*"\n',
        encoding="utf-8",
    )
    fake.chmod(0o755)
    monkeypatch.setenv("PATH", f"{bin_dir}{os.pathsep}{os.environ['PATH']}")
    monkeypatch.setenv("PWD", "/somewhere/else")

    workspace = tmp_path / "ws"
    workspace.mkdir()
    task = [t for t in load_dataset_tasks(suite="chat_triage", split="val") if t.task_id == "chat_hello"][0]
    ctx = ArmExecutionContext(
        task=task,
        model=ModelSpec(name="m", provider="openai", model_id="qwen3:1.7b", base_url=None),
        workspace_dir=workspace,
        trace_path=tmp_path / "trace.jsonl",
    )
    out = run_opencode_arm(ctx)
    assert f"cwd={workspace.resolve()}" in out.response_text
    assert f"pwd={workspace}" in out.response_text
    assert "--standalone" in out.response_text
    assert "--auto" in out.response_text


def test_opencode_arm_points_its_ollama_provider_at_the_model_server(tmp_path: Path, monkeypatch: Any) -> None:
    import json
    import os

    from eval_suite.token_efficiency import run_opencode_arm

    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    fake = bin_dir / "opencode"
    fake.write_text(
        "#!/bin/sh\n"
        'printf \'%s\' "$OPENCODE_CONFIG_CONTENT" > "$PWD/config.json"\n'
        'printf \'{"type":"text","part":{"type":"text","text":"done"}}\\n\'\n',
        encoding="utf-8",
    )
    fake.chmod(0o755)
    monkeypatch.setenv("PATH", f"{bin_dir}{os.pathsep}{os.environ['PATH']}")

    workspace = tmp_path / "ws"
    workspace.mkdir()
    task = [t for t in load_dataset_tasks(suite="chat_triage", split="val") if t.task_id == "chat_hello"][0]
    ctx = ArmExecutionContext(
        task=task,
        model=ModelSpec(name="m", provider="ollama", model_id="qwen3:1.7b", base_url="http://gpu-host:11434/v1"),
        workspace_dir=workspace,
        trace_path=tmp_path / "trace.jsonl",
    )
    run_opencode_arm(ctx)
    config = json.loads((workspace / "config.json").read_text(encoding="utf-8"))
    assert config["providers"]["ollama"]["settings"]["baseURL"] == "http://gpu-host:11434/v1"


def test_proxy_sends_native_ollama_paths_to_the_server_root() -> None:
    from eval_suite.token_proxy import TokenAllocationProxy

    proxy = TokenAllocationProxy("https://gpu-host.example/v1")
    assert proxy._upstream_url("/api/tags") == "https://gpu-host.example/api/tags"
    assert proxy._upstream_url("/v1/chat/completions") == "https://gpu-host.example/v1/chat/completions"


def _key_ctx(tmp_path: Path, workspace: Path, codebox_bin: Path | None = None) -> ArmExecutionContext:
    task = [t for t in load_dataset_tasks(suite="chat_triage", split="val") if t.task_id == "chat_hello"][0]
    model = ModelSpec(
        name="k",
        provider="openai",
        model_id="cloud-model",
        base_url="https://api.example.test/v1",
        opencode_model="cloudapi/cloud-model",
        api_key_env="EVAL_TEST_KEY",
    )
    extra = {"codebox_bin": codebox_bin} if codebox_bin is not None else {}
    return ArmExecutionContext(task=task, model=model, workspace_dir=workspace, trace_path=tmp_path / "trace.jsonl", **extra)


def test_opencode_arm_passes_the_api_key_to_its_provider(tmp_path: Path, monkeypatch: Any) -> None:
    import json
    import os

    from eval_suite.token_efficiency import run_opencode_arm

    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    fake = bin_dir / "opencode"
    fake.write_text(
        "#!/bin/sh\n"
        'printf \'%s\' "$OPENCODE_CONFIG_CONTENT" > "$PWD/config.json"\n'
        'printf \'{"type":"text","part":{"type":"text","text":"done"}}\\n\'\n',
        encoding="utf-8",
    )
    fake.chmod(0o755)
    monkeypatch.setenv("PATH", f"{bin_dir}{os.pathsep}{os.environ['PATH']}")
    monkeypatch.setenv("EVAL_TEST_KEY", "sk-test-123")
    workspace = tmp_path / "ws"
    workspace.mkdir()
    run_opencode_arm(_key_ctx(tmp_path, workspace))
    config = json.loads((workspace / "config.json").read_text(encoding="utf-8"))
    assert config["providers"]["cloudapi"]["settings"]["apiKey"] == "sk-test-123"
    assert config["providers"]["cloudapi"]["settings"]["baseURL"] == "https://api.example.test/v1"


def test_codebox_rig_arm_passes_the_api_key_to_the_rig(tmp_path: Path, monkeypatch: Any) -> None:
    from eval_suite.token_efficiency import run_codebox_rig_arm

    seen = tmp_path / "key.txt"
    fake = tmp_path / "codebox-rig"
    fake.write_text(f'#!/bin/sh\nprintf \'%s\' "$CODEBOX_API_KEY" > "{seen}"\n', encoding="utf-8")
    fake.chmod(0o755)
    monkeypatch.setenv("EVAL_TEST_KEY", "sk-test-456")
    workspace = tmp_path / "ws"
    workspace.mkdir()
    run_codebox_rig_arm(_key_ctx(tmp_path, workspace, codebox_bin=fake))
    assert seen.read_text(encoding="utf-8") == "sk-test-456"


def test_codebox_rig_arm_runs_the_rig_on_its_kernel_loop(tmp_path: Path) -> None:
    from eval_suite.token_efficiency import run_codebox_rig_arm

    seen = tmp_path / "args.txt"
    fake = tmp_path / "codebox-rig"
    fake.write_text(f'#!/bin/sh\nprintf \'%s\\n\' "$@" > "{seen}"\n', encoding="utf-8")
    fake.chmod(0o755)
    workspace = tmp_path / "ws"
    workspace.mkdir()
    run_codebox_rig_arm(_key_ctx(tmp_path, workspace, codebox_bin=fake))
    assert "--kernel" in seen.read_text(encoding="utf-8").splitlines()


def test_codebox_rig_arm_keeps_the_rigs_response_outcome(tmp_path: Path) -> None:
    from eval_suite.token_efficiency import run_codebox_rig_arm

    fake = tmp_path / "codebox-rig"
    fake.write_text('#!/bin/sh\nprintf \'{"response": "Hello!", "touched_files": [], "response_outcome": "done"}\'\n', encoding="utf-8")
    fake.chmod(0o755)
    workspace = tmp_path / "ws"
    workspace.mkdir()
    out = run_codebox_rig_arm(_key_ctx(tmp_path, workspace, codebox_bin=fake))
    assert out.response_text == "Hello!"
    assert out.response_outcome == "done"


def test_matrix_stops_before_any_trial_when_the_rig_has_no_kernel_loop(tmp_path: Path) -> None:
    from eval_suite.token_efficiency import run_token_matrix

    fake = tmp_path / "codebox-rig"
    fake.write_text("#!/bin/sh\necho 'Usage: codebox-rig [OPTIONS]'\n", encoding="utf-8")
    fake.chmod(0o755)
    tasks = [t for t in load_dataset_tasks(suite="chat_triage", split="val") if t.task_id == "chat_hello"]
    model = ModelSpec(name="m", provider="openai", model_id="m", base_url=None)
    try:
        run_token_matrix(arms=["codebox-rig"], models=[model], tasks=tasks, repeats=1, codebox_bin=fake, use_proxy=False)
    except ValueError as error:
        assert "no kernel loop" in str(error)
    else:
        raise AssertionError("the matrix ran with a rig that has no kernel loop")


def test_registry_has_a_haiku_model_on_the_anthropic_api() -> None:
    from eval_suite.token_efficiency import default_models_registry

    spec = default_models_registry()["claude-haiku-api"]
    assert spec.model_id == "claude-haiku-5-5"
    assert spec.base_url == "https://api.anthropic.com/v1"
    assert spec.api_key_env == "ANTHROPIC_API_KEY"


def test_proxy_counts_the_tokens_of_a_streamed_reply() -> None:
    with _MockOpenAIServer(reply_text="streamed answer", prompt_tokens=60, completion_tokens=10) as upstream:
        with TokenAllocationProxy(upstream.base_url) as proxy:
            body = {"model": "m", "stream": True, "messages": [{"role": "user", "content": "hi"}]}
            req = urllib.request.Request(
                proxy.base_url + "/chat/completions",
                data=json.dumps(body).encode("utf-8"),
                headers={"Content-Type": "application/json"},
                method="POST",
            )
            with urllib.request.urlopen(req, timeout=10) as resp:
                text = resp.read().decode("utf-8")
            records = proxy.snapshot_records()
    assert "streamed answer" in text
    assert upstream.received_bodies[0]["stream_options"] == {"include_usage": True}
    assert len(records) == 1
    assert records[0].provider_prompt_tokens == 60
    assert records[0].provider_completion_tokens == 10
