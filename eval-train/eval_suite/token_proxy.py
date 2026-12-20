"""Harness-agnostic local HTTP reverse proxy for wire-level token-allocation accounting.

Sits transparently in front of any OpenAI-compatible inference server (Ollama, `llama-server`,
LM Studio, vLLM, or cloud proxy) and intercepts `/v1/chat/completions` requests from ANY
scaffold (`bare`, `opencode`, `codebox-rig`, etc.).

For every request, records the exact wire-level character/token allocation by bucket:
  - `system_base_est_tokens`: system/developer prompt messages
  - `tool_schemas_est_tokens`: `tools` / `functions` JSON array
  - `history_turns_est_tokens`: prior assistant/user messages before the latest user turn
  - `tool_observations_est_tokens`: `role == "tool"` (and `role == "function"`) messages
  - `user_prompt_est_tokens`: final user text turn
  - `wrapper_overhead_est_tokens`: `provider_prompt_tokens - sum(above)` (isolates chat template /
    server framing overhead)

Zero third-party dependencies (stdlib `http.server` + `urllib.request` + `threading`).
"""

from __future__ import annotations

import json
import math
import os
import threading
import time
import urllib.error
import urllib.request
from dataclasses import asdict, dataclass
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any


def _est_tokens(chars: int) -> int:
    return math.ceil(chars / 4) if chars > 0 else 0


def _content_chars(content: Any) -> int:
    if content is None:
        return 0
    if isinstance(content, str):
        return len(content)
    if isinstance(content, list):
        total = 0
        for part in content:
            if isinstance(part, str):
                total += len(part)
            elif isinstance(part, dict):
                if "text" in part and isinstance(part["text"], str):
                    total += len(part["text"])
                else:
                    total += len(json.dumps(part, separators=(",", ":")))
        return total
    return len(json.dumps(content, separators=(",", ":")))


@dataclass
class WireTokenAllocation:
    timestamp: float
    path: str
    model: str
    status_code: int
    latency_ms: int
    system_base_est_tokens: int
    tool_schemas_est_tokens: int
    history_turns_est_tokens: int
    tool_observations_est_tokens: int
    user_prompt_est_tokens: int
    provider_prompt_tokens: int
    provider_completion_tokens: int
    wrapper_overhead_est_tokens: int
    active_tool_count: int
    message_count: int
    usage_observed: bool = False
    counted_prompt_tokens: int | None = None
    reserved_output_tokens: int | None = None
    requested_output_tokens: int | None = None
    reasoning_effort: str | None = None
    original_prompt_tokens: int | None = None
    omitted_messages: int = 0
    reasoning_budget_tokens: int | None = None


def decompose_openai_chat_request(
    req_body: dict[str, Any],
    resp_body: dict[str, Any] | None = None,
    *,
    path: str = "/v1/chat/completions",
    status_code: int = 200,
    latency_ms: int = 0,
) -> WireTokenAllocation:
    """Decomposes an OpenAI `/chat/completions` JSON request + response into token buckets."""
    messages = req_body.get("messages") or []
    tools = req_body.get("tools") or req_body.get("functions") or []

    system_chars = 0
    history_chars = 0
    obs_chars = 0
    user_prompt_chars = 0

    last_user_idx = -1
    for idx, msg in enumerate(messages):
        if isinstance(msg, dict) and msg.get("role") == "user":
            last_user_idx = idx

    for idx, msg in enumerate(messages):
        if not isinstance(msg, dict):
            continue
        role = str(msg.get("role", ""))
        chars = _content_chars(msg.get("content"))
        if msg.get("tool_calls"):
            chars += len(json.dumps(msg["tool_calls"], separators=(",", ":")))

        if role in ("system", "developer"):
            system_chars += chars
        elif role in ("tool", "function"):
            obs_chars += chars + len(str(msg.get("name", "")))
        elif role == "user":
            if idx == last_user_idx:
                user_prompt_chars += chars
            else:
                history_chars += chars
        else:
            history_chars += chars

    tools_chars = len(json.dumps(tools, separators=(",", ":"))) if tools else 0

    sys_tok = _est_tokens(system_chars)
    tool_tok = _est_tokens(tools_chars)
    hist_tok = _est_tokens(history_chars)
    obs_tok = _est_tokens(obs_chars)
    user_tok = _est_tokens(user_prompt_chars)

    usage = (resp_body or {}).get("usage") or {}
    if not isinstance(usage, dict):
        usage = {}
    counts = (usage.get("prompt_tokens", usage.get("input_tokens")),
              usage.get("completion_tokens", usage.get("output_tokens")))
    observed = all(type(n) is int and n >= 0 for n in counts)
    provider_prompt, provider_completion = counts if observed else (0, 0)
    est_sum = sys_tok + tool_tok + hist_tok + obs_tok + user_tok
    wrapper_overhead = (provider_prompt - est_sum) if provider_prompt > 0 else 0

    return WireTokenAllocation(
        timestamp=round(time.time(), 3),
        path=path,
        model=str(req_body.get("model", "")),
        status_code=status_code,
        latency_ms=latency_ms,
        system_base_est_tokens=sys_tok,
        tool_schemas_est_tokens=tool_tok,
        history_turns_est_tokens=hist_tok,
        tool_observations_est_tokens=obs_tok,
        user_prompt_est_tokens=user_tok,
        provider_prompt_tokens=provider_prompt,
        provider_completion_tokens=provider_completion,
        wrapper_overhead_est_tokens=wrapper_overhead,
        active_tool_count=len(tools),
        message_count=len(messages),
        usage_observed=observed,
    )


def _ask_for_stream_usage(raw_body: bytes) -> bytes:
    """Asks a streamed chat request to end with a usage chunk, so the proxy sees the provider's counts."""
    try:
        body = json.loads(raw_body.decode("utf-8"))
    except Exception:  # noqa: BLE001
        return raw_body
    if not isinstance(body, dict) or not body.get("stream"):
        return raw_body
    options = body.get("stream_options") if isinstance(body.get("stream_options"), dict) else {}
    if options.get("include_usage"):
        return raw_body
    body["stream_options"] = {**options, "include_usage": True}
    return json.dumps(body).encode("utf-8")


def _stream_usage(resp_bytes: bytes) -> dict[str, Any] | None:
    """Returns the last usage block of a server-sent-events reply, as a response body holding it."""
    usage = None
    for line in resp_bytes.decode("utf-8", errors="replace").splitlines():
        if not line.startswith("data:"):
            continue
        try:
            chunk = json.loads(line[len("data:"):].strip())
        except Exception:  # noqa: BLE001
            continue
        if isinstance(chunk, dict) and isinstance(chunk.get("usage"), dict):
            usage = chunk["usage"]
    if usage is None:
        return None
    return {"usage": usage}


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None


def _open_upstream(req, timeout, desktop_key):
    if desktop_key is None:
        return urllib.request.urlopen(req, timeout=timeout)
    if req.full_url != "http://127.0.0.1:8080/v1/chat/completions" or req.get_method() != "POST":
        raise ValueError("unexpected desktop inference endpoint")
    req.remove_header("Authorization")
    req.add_unredirected_header("Authorization", "Bearer " + desktop_key)
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), _NoRedirect())
    return opener.open(req, timeout=timeout)


def _desktop_metadata(path, key, timeout, payload=None):
    if path not in ("/props", "/apply-template", "/tokenize"):
        raise ValueError("unexpected counting endpoint")
    data = None
    if payload is not None:
        data = json.dumps(payload).encode()
    request = urllib.request.Request(
        "http://127.0.0.1:8080" + path, data=data,
        headers={"Authorization": "Bearer " + key, "Content-Type": "application/json"},
    )
    client = urllib.request.build_opener(urllib.request.ProxyHandler({}), _NoRedirect())
    with client.open(request, timeout=timeout) as response:
        return json.load(response)


def _count_prompt(body, key, timeout):
    rendered = _desktop_metadata("/apply-template", key, timeout, body)["prompt"]
    if not isinstance(rendered, str) or not rendered:
        raise ValueError("missing rendered chat prompt")
    payload = dict(content=rendered, add_special=True, parse_special=True)
    tokens = _desktop_metadata("/tokenize", key, timeout, payload)["tokens"]
    if not isinstance(tokens, list) or not tokens or any(type(t) is not int for t in tokens):
        raise ValueError("invalid desktop token count")
    return len(tokens)


class TokenAllocationProxy:
    """Thread-backed local HTTP reverse proxy logging OpenAI-compatible wire token allocation."""

    def __init__(
        self,
        upstream_base_url: str,
        *,
        log_path: Path | None = None,
        host: str = "127.0.0.1",
        port: int = 0,
        timeout_secs: float = 180.0,
        expected_model: str | None = None,
        token_limit: int | None = None,
        reasoning_effort: str | None = None,
        max_output_tokens: int | None = None,
        context_window: int | None = None,
        reply_reserve: int | None = None,
    ) -> None:
        self.upstream_base_url = upstream_base_url.rstrip("/")
        self._desktop_key = None
        # Only the controller can opt in. The worker sees its usual placeholder.
        if expected_model is not None and os.environ.get("CODEBOX_EVAL_DESKTOP") == "1":
            if (host, self.upstream_base_url, expected_model) != (
                "127.0.0.1", "http://127.0.0.1:8080/v1", "coder"
            ):
                raise ValueError("desktop evaluation requires the local coder endpoint")
            self._desktop_key = Path("/etc/codebox-model/evaluator.key").read_text().strip()
            if not self._desktop_key or not self._desktop_key.isalnum():
                raise ValueError("invalid desktop evaluator configuration")
            if token_limit is not None and context_window is None:
                raise ValueError("pin context_window for desktop trials")
        self.context_window = context_window
        self.full_window = context_window is not None and token_limit is None and max_output_tokens is None
        self.reply_reserve = reply_reserve
        if reply_reserve is not None and (not self.full_window or type(reply_reserve) is not int
                                          or not 0 < reply_reserve < context_window):
            raise ValueError("invalid local reply reserve")
        if context_window is not None:
            if self._desktop_key is None or (not self.full_window and (not max_output_tokens or not token_limit)):
                raise ValueError("context_window needs desktop metering and both limits")
            props = _desktop_metadata("/props", self._desktop_key, timeout_secs)
            if props["default_generation_settings"]["n_ctx"] != context_window:
                raise ValueError("desktop context window changed")
        self.log_path = log_path
        self.timeout_secs = timeout_secs
        self.expected_model = expected_model
        self.token_limit = token_limit
        self.reasoning_effort = reasoning_effort
        self.max_output_tokens = max_output_tokens
        self.blocked = None
        self._requests = threading.Lock()
        self._lock = threading.Lock()
        self.records: list[WireTokenAllocation] = []
        self._server = ThreadingHTTPServer((host, port), self._make_handler())
        if expected_model is not None:
            # Drain the last upstream request before another arm gets the provider.
            self._server.daemon_threads = False
        self._thread: threading.Thread | None = None

    @property
    def base_url(self) -> str:
        host, port = self._server.server_address[:2]
        return f"http://{host}:{port}/v1"

    @property
    def root_url(self) -> str:
        host, port = self._server.server_address[:2]
        return f"http://{host}:{port}"

    def start(self) -> "TokenAllocationProxy":
        self._thread = threading.Thread(target=self._server.serve_forever, daemon=True)
        self._thread.start()
        return self

    def stop(self) -> None:
        self._server.shutdown()
        self._server.server_close()
        if self._thread is not None:
            self._thread.join(timeout=5.0)

    def clear_records(self) -> None:
        with self._lock:
            self.records.clear()

    def snapshot_records(self) -> list[WireTokenAllocation]:
        with self._lock:
            return list(self.records)

    def _observe_reply(self, response: bytes) -> None:
        """Optional in-memory response measurements before the worker resumes."""

    # A meter that answers some calls itself, or changes a request before it is sent, sets this.
    rewrites_requests = False

    def _answer(self, body: dict, counted: int | None):
        """A stored or fixed answer for this metered call as (status, headers, bytes), or None to ask the
        provider. May change `body` (for example to add a seed) when `rewrites_requests` is set."""
        return None

    def _observe_call(self, body: dict, status: int, headers: dict, response: bytes, alloc, answered: bool) -> None:
        """Called once per metered chat call after its usage is recorded."""

    def _record(self, alloc: WireTokenAllocation) -> None:
        with self._lock:
            self.records.append(alloc)
            if self.log_path is not None:
                self.log_path.parent.mkdir(parents=True, exist_ok=True)
                with self.log_path.open("a", encoding="utf-8") as fh:
                    record = asdict(alloc)
                    if alloc.reasoning_budget_tokens is None:
                        record.pop("reasoning_budget_tokens")
                    fh.write(json.dumps(record) + "\n")

    def _upstream_url(self, path: str) -> str:
        base = self.upstream_base_url
        if base.endswith("/v1") and path.startswith("/v1/"):
            return base + path[3:]
        if base.endswith("/v1") and path.startswith("/api/"):
            return base[:-3] + path
        if not path.startswith("/"):
            return f"{base}/{path}"
        return f"{base}{path}"

    def _generation(self, body):
        if self.full_window:
            limits = [self.context_window]
            for field in ("max_tokens", "max_completion_tokens", "n_predict"):
                if field in body:
                    value = body.pop(field)
                    if type(value) is not int or value < 1:
                        self.blocked = "unexpected request"
                        return None
                    limits.append(value)
            body["max_tokens"] = min(limits)
            effort = body.pop("reasoning", None)
            if isinstance(effort, dict):
                effort = effort.get("effort")
            effort = body.get("reasoning_effort", effort)
            if effort is None:
                effort = self.reasoning_effort
            if effort not in (self.reasoning_effort, "none"):
                self.blocked = "unexpected request"
                return None
            if effort is not None:
                body["reasoning_effort"] = effort
        else:
            if self.reasoning_effort is not None:
                body.pop("reasoning", None)
                body["reasoning_effort"] = self.reasoning_effort
            if self.max_output_tokens is not None:
                body.pop("max_completion_tokens", None)
                body["max_tokens"] = self.max_output_tokens
        return body.get("max_tokens")

    def _fit_history(self, body, count):
        if self.reply_reserve is None:
            return count, 0
        budget = self.context_window - min(body["max_tokens"], self.reply_reserve)
        if count <= budget:
            return count, 0
        messages = body["messages"]
        exchanges = []
        for index, message in enumerate(messages):
            if message["role"] == "assistant":
                end = index + 1
                while end < len(messages) and messages[end]["role"] in ("tool", "function"):
                    end += 1
                exchanges.append((index, end))
        if len(exchanges) < 2:
            return count, 0
        low, high = 1, len(exchanges) - 1
        best = messages
        while low <= high:
            middle = (low + high) // 2
            omitted = {i for start, end in exchanges[:middle] for i in range(start, end)}
            retained = [m for i, m in enumerate(messages) if i not in omitted]
            body["messages"] = retained
            measured = _count_prompt(body, self._desktop_key, self.timeout_secs)
            if measured <= budget or (count > budget and measured < count):
                best, count = retained, measured
            if measured <= budget:
                high = middle - 1
            else:
                low = middle + 1
        body["messages"] = best
        return count, len(messages) - len(best)

    def _reserve(self, body, spend):
        if body.get("n", 1) != 1 or body.get("best_of", 1) != 1:
            self.blocked = "unexpected request"
            return None
        body.pop("n_predict", None)
        try:
            original = _count_prompt(body, self._desktop_key, self.timeout_secs)
            count, omitted = self._fit_history(body, original)
        except (OSError, ValueError, KeyError, TypeError):
            self.blocked = "token count unavailable"
            return None
        capacity = self.context_window
        if self.token_limit is not None:
            capacity = min(capacity, self.token_limit - spend)
        remaining = capacity - count
        if remaining <= 0:
            self.blocked = "limit"
            return None
        # A local first-edit request leaves max_tokens - reasoning_budget_tokens
        # for visible output. Exact context fitting can shrink that same reply.
        requested = body["max_tokens"]
        body["max_tokens"] = min(requested, remaining)
        if self.full_window and "reasoning_budget_tokens" in body:
            budget = body["reasoning_budget_tokens"]
            if type(budget) is not int or not 0 <= budget <= requested:
                self.blocked = "unexpected request"
                return None
            body["reasoning_budget_tokens"] = max(0, budget - (requested - body["max_tokens"]))
        return count, original, omitted

    def _make_handler(self) -> type[BaseHTTPRequestHandler]:
        proxy = self

        class _Handler(BaseHTTPRequestHandler):
            def log_message(self, format: str, *args: Any) -> None:  # noqa: A002
                return

            def _forward(self, method: str) -> None:
                if proxy.expected_model is None:
                    return self._relay(method)
                # Serialize budget decisions, including concurrent calls from one trial.
                with proxy._requests:
                    return self._relay(method)

            def _relay(self, method: str) -> None:
                length = int(self.headers.get("Content-Length", "0") or "0")
                raw_body = self.rfile.read(length) if length > 0 else b""
                counted = None
                answer = None
                if method == "POST" and "chat/completions" in self.path:
                    raw_body = _ask_for_stream_usage(raw_body)
                if proxy.expected_model is not None:
                    try:
                        body = json.loads(raw_body)
                    except (ValueError, UnicodeError):
                        body = None
                    records = proxy.snapshot_records()
                    spend = sum(r.provider_prompt_tokens + r.provider_completion_tokens for r in records)
                    if (method != "POST" or self.path != "/v1/chat/completions"
                            or not isinstance(body, dict) or body.get("model") != proxy.expected_model):
                        proxy.blocked = "unexpected request"
                    elif any(not r.usage_observed for r in records):
                        proxy.blocked = "missing usage"
                    elif proxy.token_limit is not None and spend >= proxy.token_limit:
                        proxy.blocked = "limit"
                    if proxy.blocked:
                        self.send_error(403, proxy.blocked)
                        return
                    requested = proxy._generation(body)
                    if proxy.blocked:
                        self.send_error(403, proxy.blocked)
                        return
                    if proxy.context_window is not None:
                        reservation = proxy._reserve(body, spend)
                        if proxy.blocked:
                            self.send_error(403, proxy.blocked)
                            return
                        counted, original, omitted = reservation
                    answer = proxy._answer(body, counted)
                    if proxy.blocked:
                        self.send_error(403, proxy.blocked)
                        return
                    if (proxy.context_window is not None or proxy.max_output_tokens is not None
                            or proxy.reasoning_effort is not None or proxy.rewrites_requests):
                        raw_body = json.dumps(body).encode()
                target = proxy._upstream_url(self.path)
                fwd_headers = {
                    k: v
                    for k, v in self.headers.items()
                    if k.lower() not in ("host", "content-length", "accept-encoding", "connection")
                }
                req = urllib.request.Request(
                    target,
                    data=raw_body if method in ("POST", "PUT", "PATCH") else None,
                    headers=fwd_headers,
                    method=method,
                )

                t0 = time.perf_counter()
                status = 200
                resp_bytes = b""
                resp_headers: dict[str, str] = {"Content-Type": "application/json"}
                try:
                    if answer is not None:
                        status, resp_headers, resp_bytes = answer
                    else:
                        with _open_upstream(req, proxy.timeout_secs, proxy._desktop_key) as resp:
                            status = resp.status
                            resp_bytes = resp.read()
                            resp_headers = {
                                k: v
                                for k, v in resp.headers.items()
                                if k.lower() not in ("transfer-encoding", "connection", "content-length")
                            }
                except urllib.error.HTTPError as err:
                    status = err.code
                    resp_bytes = err.read()
                except Exception as exc:  # noqa: BLE001
                    status = 502
                    resp_bytes = json.dumps({"error": f"proxy upstream error: {exc}"}).encode("utf-8")

                latency_ms = int((time.perf_counter() - t0) * 1000)

                if method == "POST" and "chat/completions" in self.path:
                    try:
                        req_json = json.loads(raw_body.decode("utf-8"))
                    except Exception:  # noqa: BLE001
                        req_json = {}
                    try:
                        resp_json = json.loads(resp_bytes.decode("utf-8"))
                    except Exception:  # noqa: BLE001
                        resp_json = _stream_usage(resp_bytes)
                    if proxy.expected_model is not None and isinstance(req_json,dict) and req_json.get("stream"):
                        mime=next((v for k,v in resp_headers.items() if k.lower()=="content-type"),"")
                        if status==200 and not mime.lower().startswith("text/event-stream"):
                            proxy.blocked="invalid stream"
                    if isinstance(req_json, dict):
                        alloc = decompose_openai_chat_request(
                            req_json,
                            resp_json if isinstance(resp_json, dict) else None,
                            path=self.path,
                            status_code=status,
                            latency_ms=latency_ms,
                        )
                        if counted is not None:
                            alloc.counted_prompt_tokens = counted
                            alloc.original_prompt_tokens = original
                            alloc.omitted_messages = omitted
                            alloc.reserved_output_tokens = req_json["max_tokens"]
                            alloc.requested_output_tokens = requested
                            alloc.reasoning_effort = req_json.get("reasoning_effort")
                            if proxy.full_window:
                                alloc.reasoning_budget_tokens = req_json.get("reasoning_budget_tokens")
                            # A reply the meter answered itself (a stored reply) did not come from the provider: its
                            # counts are the stored call's, and clock text the digest neutralises can change the count.
                            if answer is None and (not alloc.usage_observed or alloc.provider_prompt_tokens != counted
                                                   or alloc.provider_completion_tokens > alloc.reserved_output_tokens):
                                proxy.blocked = "usage mismatch"
                        proxy._observe_reply(resp_bytes)
                        proxy._record(alloc)
                        if proxy.expected_model is not None:
                            proxy._observe_call(req_json, status, resp_headers, resp_bytes, alloc, answer is not None)

                self.send_response(status)
                for k, v in resp_headers.items():
                    self.send_header(k, v)
                self.send_header("Content-Length", str(len(resp_bytes)))
                self.end_headers()
                self.wfile.write(resp_bytes)

            def do_GET(self) -> None:  # noqa: N802
                self._forward("GET")

            def do_POST(self) -> None:  # noqa: N802
                self._forward("POST")

        return _Handler

    def __enter__(self) -> "TokenAllocationProxy":
        return self.start()

    def __exit__(self, *_exc: Any) -> None:
        self.stop()
