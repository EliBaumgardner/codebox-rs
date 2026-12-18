"""Cover the Linux entry point and the independent evaluation transport."""

import io
import json
from pathlib import Path
import runpy
import urllib.request

import pytest

from eval_suite import token_proxy


@pytest.mark.parametrize(
    "args,env,expected",
    [
        ([], {}, True),
        (["--mode", "readonly", "--provider", "openai", "--model=coder"], {}, True),
        (["--provider=bridge"], {}, False),
        (["--model", "another"], {}, False),
        ([], {"CODEBOX_BASE_URL": "https://example.org/v1"}, False),
        ([], {"OPENAI_API_KEY": "configured"}, False),
        ([], {"CODEBOX_PROVIDER": "gemini"}, False),
    ],
)
def test_default_desktop_only(args, env, expected):
    entry = Path(__file__).resolve().parents[2] / "scripts/codebox-pc"
    assert runpy.run_path(str(entry))["use_desktop"](args, env) is expected


def test_meter_uses_controller_identity_only_for_desktop(monkeypatch, tmp_path):
    monkeypatch.setenv("CODEBOX_EVAL_DESKTOP", "1")
    local = "http://127.0.0.1:8080/v1"
    for endpoint, model in [(local, "other"), ("https://example.org/v1", "coder")]:
        with pytest.raises(ValueError, match="local coder"):
            token_proxy.TokenAllocationProxy(endpoint, expected_model=model)

    log = tmp_path / "wire.jsonl"
    response = json.dumps({"usage": {"prompt_tokens": 12, "completion_tokens": 4}}).encode()
    original = Path.read_text

    def read(path, *args, **kwargs):
        if path == Path("/etc/codebox-model/evaluator.key"):
            return "testModelOnly"
        return original(path, *args, **kwargs)

    monkeypatch.setattr(Path, "read_text", read)
    replies = []
    original_open = urllib.request.OpenerDirector.open

    def open_request(self, req, *args, **kwargs):
        if isinstance(req, urllib.request.Request) and req.full_url.startswith(local):
            replies.append(req)
            result = io.BytesIO(response)
            result.status = 200
            result.headers = {"Content-Type": "application/json"}
            return result
        return original_open(self, req, *args, **kwargs)

    monkeypatch.setattr(urllib.request.OpenerDirector, "open", open_request)
    with token_proxy.TokenAllocationProxy(local, expected_model="coder", log_path=log) as proxy:
        req = urllib.request.Request(
            proxy.base_url + "/chat/completions",
            data=b'{"model":"coder","messages":[]}',
            headers={"Authorization": "Bearer local"},
        )
        with urllib.request.urlopen(req, timeout=5) as res:
            assert res.read() == response
        assert proxy.snapshot_records()[0].provider_prompt_tokens == 12
    assert len(replies) == 1
    assert replies[0].get_header("Authorization") == "Bearer testModelOnly"
    assert "Authorization" not in replies[0].headers
    assert "testModelOnly" not in log.read_text()
    with pytest.raises(ValueError, match="unexpected desktop"):
        token_proxy._open_upstream(urllib.request.Request(local + "/models"), 1, "unused")


def test_local_history_keeps_instructions_and_latest_exchange(monkeypatch):
    monkeypatch.setenv("CODEBOX_EVAL_DESKTOP", "1")
    monkeypatch.setattr(Path, "read_text", lambda *args: "exampleOnly")
    monkeypatch.setattr(token_proxy, "_desktop_metadata",
                        lambda *args: {"default_generation_settings": {"n_ctx": 16384}})
    counts = {9: 17200, 6: 11900, 4: 5000}

    def count(body, key, timeout):
        return counts[len(body["messages"])]

    monkeypatch.setattr(token_proxy, "_count_prompt", count)
    history = [
        dict(role="system", content="constraints"), dict(role="user", content="task"),
        dict(role="assistant", tool_calls=[dict(id="a"), dict(id="b")]),
        dict(role="tool", tool_call_id="a"), dict(role="tool", tool_call_id="b"),
        dict(role="assistant", tool_calls=[dict(id="c")]), dict(role="tool", tool_call_id="c"),
        dict(role="assistant", tool_calls=[dict(id="d")]), dict(role="tool", tool_call_id="d"),
    ]
    options = dict(context_window=16384, expected_model="coder", reasoning_effort="medium", reply_reserve=4096)
    with token_proxy.TokenAllocationProxy("http://127.0.0.1:8080/v1", **options) as proxy:
        body = dict(messages=history, max_tokens=16384)
        assert proxy._reserve(body, 159759) == (11900, 17200, 3)
        assert body["messages"] == history[:2] + history[5:]
        assert body["max_tokens"] == 4484
        counts[6] = 14200
        body = dict(messages=history, max_tokens=16384)
        assert proxy._reserve(body, 159759) == (5000, 17200, 5)
        assert body["messages"] == history[:2] + history[-2:]
        body = dict(messages=history[:2] + history[5:], max_tokens=512)
        assert proxy._reserve(body, 159759) == (14200, 14200, 0)
        assert body["max_tokens"] == 512


def test_local_requests_keep_special_limits_and_use_remaining_context(monkeypatch):
    monkeypatch.setenv("CODEBOX_EVAL_DESKTOP", "1")
    monkeypatch.setattr(Path, "read_text", lambda *args: "exampleOnly")
    counts = iter([2615, 12169, 500, 16384])
    seen = []

    def metadata(path, key, timeout, payload=None):
        if path == "/props":
            return {"default_generation_settings": {"n_ctx": 16384}}
        if path == "/apply-template":
            return {"prompt": "rendered"}
        return {"tokens": [1] * next(counts)}

    def upstream(req, timeout, key):
        body = json.loads(req.data)
        seen.append((body["max_tokens"], body["reasoning_effort"]))
        assert "max_completion_tokens" not in body
        prompt = (2615, 12169, 500)[len(seen) - 1]
        usage = dict(prompt_tokens=prompt, completion_tokens=100)
        response = io.BytesIO(json.dumps(dict(usage=usage)).encode())
        response.status = 200
        response.headers = {"Content-Type": "application/json"}
        return response

    monkeypatch.setattr(token_proxy, "_desktop_metadata", metadata)
    monkeypatch.setattr(token_proxy, "_open_upstream", upstream)
    local = "http://127.0.0.1:8080/v1"
    options = dict(context_window=16384, expected_model="coder", reasoning_effort="medium")
    with token_proxy.TokenAllocationProxy(local, **options) as proxy:
        url = proxy.base_url + "/chat/completions"
        recovery = dict(max_completion_tokens=512, reasoning_effort="none")
        for fields in ({}, dict(max_tokens=16384), recovery):
            data = json.dumps(dict(model="coder", **fields)).encode()
            urllib.request.urlopen(url, data, timeout=5).close()
        assert seen == [(13769, "medium"), (4215, "medium"), (512, "none")]
        assert proxy.snapshot_records()[-1].requested_output_tokens == 512
        with pytest.raises(urllib.error.HTTPError, match="403"):
            urllib.request.urlopen(url, data, timeout=5)
        assert proxy.blocked == "limit"


@pytest.mark.parametrize("failure", [None, "missing", "mismatch", "overrun", "oversize"])
def test_desktop_reserves_before_inference(monkeypatch, failure):
    monkeypatch.setenv("CODEBOX_EVAL_DESKTOP", "1")
    monkeypatch.setattr(Path, "read_text", lambda *args: "exampleOnly")
    requests = []
    counts = iter([21, 10, 4])

    def metadata(path, key, timeout, payload=None):
        if path == "/props":
            return {"default_generation_settings": {"n_ctx": 24}}
        if path == "/apply-template":
            assert payload["tools"] and payload["messages"]
            return {"prompt": "includes tool definitions"}
        assert path == "/tokenize" and payload["parse_special"]
        if failure == "missing":
            return {}
        if failure == "oversize":
            return {"tokens": [1] * 25}
        return {"tokens": [1] * next(counts)}

    def upstream(req, timeout, key):
        body = json.loads(req.data)
        requests.append(body["max_tokens"])
        assert "n_predict" not in body and "max_completion_tokens" not in body
        prompt = 21 if len(requests) == 1 else 10
        if failure == "mismatch":
            prompt += 1
        usage = dict(prompt_tokens=prompt, completion_tokens=4 if failure == "overrun" else 2)
        result = io.BytesIO(json.dumps(dict(usage=usage)).encode())
        result.status = 200
        result.headers = {"Content-Type": "application/json"}
        return result

    monkeypatch.setattr(token_proxy, "_desktop_metadata", metadata)
    monkeypatch.setattr(token_proxy, "_open_upstream", upstream)
    local = "http://127.0.0.1:8080/v1"
    settings = dict(expected_model="coder", token_limit=37, max_output_tokens=8)
    with pytest.raises(ValueError, match="window changed"):
        token_proxy.TokenAllocationProxy(local, context_window=48, **settings)
    with token_proxy.TokenAllocationProxy(local, context_window=24, **settings) as proxy:
        body = dict(model="coder", messages=[{"role": "user", "content": "hi"}],
                    tools=[{"type": "function"}], n_predict=200, max_completion_tokens=200)
        url = proxy.base_url + "/chat/completions"
        data = json.dumps(body).encode()
        if failure not in ("missing", "oversize"):
            urllib.request.urlopen(url, data, timeout=5).close()
        if failure is None:
            urllib.request.urlopen(url, data, timeout=5).close()
            assert requests == [3, 4]
            assert [r.counted_prompt_tokens for r in proxy.snapshot_records()] == [21, 10]
        with pytest.raises(urllib.error.HTTPError, match="403"):
            urllib.request.urlopen(url, data, timeout=5)
        if failure in ("missing", "oversize"):
            assert not requests
        elif failure:
            assert requests == [3] and proxy.blocked == "usage mismatch"
        else:
            assert requests == [3, 4] and proxy.blocked == "limit"


def test_edit_allowance_survives_exact_prompt_count(monkeypatch, tmp_path):
    monkeypatch.setenv("CODEBOX_EVAL_DESKTOP", "1")
    monkeypatch.setattr(Path, "read_text", lambda *args: "testOnly")
    monkeypatch.setattr(token_proxy, "_desktop_metadata",
                        lambda *args: {"default_generation_settings": {"n_ctx": 16384}})
    seen = []

    def upstream(req, timeout, key):
        body = json.loads(req.data)
        seen.append((body["max_tokens"], body.get("reasoning_budget_tokens")))
        usage = dict(prompt_tokens=prompt, completion_tokens=10)
        response = io.BytesIO(json.dumps(dict(usage=usage)).encode())
        response.status = 200
        response.headers = {"Content-Type": "application/json"}
        return response

    monkeypatch.setattr(token_proxy, "_count_prompt", lambda *args: prompt)
    monkeypatch.setattr(token_proxy, "_open_upstream", upstream)
    options = dict(context_window=16384, expected_model="coder", reasoning_effort="xhigh",
                   reply_reserve=4096, log_path=tmp_path / "wire.jsonl")
    with token_proxy.TokenAllocationProxy("http://127.0.0.1:8080/v1", **options) as proxy:
        url = proxy.base_url + "/chat/completions"
        body = dict(model="coder", messages=[], max_completion_tokens=4935)
        prompt = 3149
        urllib.request.urlopen(url, json.dumps(body).encode(), timeout=5).close()
        body["reasoning_budget_tokens"] = 4370
        for prompt in [3149, 12169, 16100]:
            urllib.request.urlopen(url, json.dumps(body).encode(), timeout=5).close()
        assert seen == [(4935, None), (4935, 4370), (4215, 3650), (284, 0)]
        assert [a.reasoning_budget_tokens for a in proxy.snapshot_records()] == [None, 4370, 3650, 0]
        with options["log_path"].open() as stream:
            rows = list(map(json.loads, stream))
        assert "reasoning_budget_tokens" not in rows[0]
        assert rows[2]["reasoning_budget_tokens"] == 3650
        body["reasoning_budget_tokens"] = True
        with pytest.raises(urllib.error.HTTPError, match="403"):
            urllib.request.urlopen(url, json.dumps(body).encode(), timeout=5)
        assert len(seen) == 4
