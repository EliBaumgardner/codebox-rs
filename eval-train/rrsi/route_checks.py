#!/usr/bin/env python3
"""Exercise the built harness through local provider doubles, without credentials."""

import argparse
import ctypes
import struct
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import urllib.request

ROUTES = {
    "codex-cli": "gpt-6-luna",
    "agy-cli": "gemini-4-hydrogen-high",
    "gemini-cli": "gemini-2.5-flash",
    "claude-cli": "sonnet",
    "bridge": "gemini-4-neon",
    "openai": "coder",
    "anthropic": "claude-sonnet-4-6",
    "gemini": "gemini-2.5-flash",
}
MARK = "OBSERVED-39471"


def reply(first, action):
    if not first:
        return dict(text="The read is complete.", tool_calls=[])
    name, args = {
        "allowed": ("write", dict(path="fresh.txt", content=MARK)),
        "malformed": ("read", {}),
        "read": ("read", dict(path="note.txt")),
        "missing": ("read", dict(path="missing.txt")),
        "denied": ("write", dict(path="fresh.txt", content=MARK)),
        "alias": ("write", dict(path="./fresh.txt", content=MARK)),
    }[action]
    return dict(text="Checking.", tool_calls=[dict(id="toolu_1", name=name, arguments=args)])


def native(answer, folder):
    url = json.loads(sys.argv[sys.argv.index("--mcp-config") + 1])["mcpServers"]["codebox"]["url"]
    if not url.startswith("http://127.0.0.1:"):
        raise ValueError("expected local tool host")

    def rpc(method, params, k):
        b = json.dumps(dict(jsonrpc="2.0", id=k, method=method, params=params)).encode()
        req = urllib.request.Request(
            url,
            data=b,
            headers={
                "Content-Type": "application/json",
                "Accept": "application/json, text/event-stream",
            },
        )
        s = urllib.request.urlopen(req, timeout=5).read().decode()
        return json.loads(
            s
            if s.startswith("{")
            else next(x[6:] for x in s.splitlines() if x.startswith("data: ") and '"id"' in x)
        )

    def emit(**kw):
        print(json.dumps(dict(session_id="test-sid", **kw)), flush=True)

    def send(mid, block, stop):
        emit(
            type="stream_event",
            event=dict(
                type="message_start",
                message=dict(id=mid, usage=dict(input_tokens=40, cache_read_input_tokens=10)),
            ),
        )
        emit(type="assistant", message=dict(id=mid, content=[block]))
        emit(
            type="stream_event",
            event=dict(
                type="message_delta", delta=dict(stop_reason=stop), usage=dict(output_tokens=7)
            ),
        )

    rpc(
        "initialize",
        dict(
            protocolVersion="2025-06-18",
            capabilities={},
            clientInfo=dict(name="fixture", version="1"),
        ),
        1,
    )
    emit(type="system", subtype="init", mcp_servers=[dict(name="codebox", status="connected")])
    tools = rpc("tools/list", {}, 2)["result"]["tools"]
    calls = answer["tool_calls"]
    if calls and not any(t["name"] == "read" for t in tools):
        calls.insert(0, dict(id="toolu_0", name="load_tools", arguments={}))
    for i, c in enumerate(calls):
        send(
            f"m{i}",
            dict(
                type="tool_use", id=c["id"], name="mcp__codebox__" + c["name"], input=c["arguments"]
            ),
            "tool_use",
        )
        response = rpc("tools/call", dict(name=c["name"], arguments=c["arguments"]), 3 + i)
        (folder / "returned").write_text(json.dumps(response))
    send("final", dict(type="text", text="The read is complete."), "end_turn")
    emit(type="result", subtype="success", is_error=False, result="The read is complete.")


def cli():
    folder = Path(__file__).resolve().parent
    route, action = (folder / "settings").read_text().split()
    hit = folder / "issued"
    answer = reply(not hit.exists(), action)
    hit.touch()
    if route == "bridge":
        path = Path(os.environ["CODEBOX_BRIDGE_RESPONSE_FILE"])
        (folder / "returned").write_text(
            Path(os.environ["CODEBOX_BRIDGE_REQUEST_FILE"]).read_text()
        )
        path.write_text(json.dumps(dict(answer, turn_id=os.environ["CODEBOX_BRIDGE_TURN_ID"])))
        return
    request = sys.stdin.read() if route in ("codex-cli", "claude-cli") else " ".join(sys.argv)
    if not answer["tool_calls"]:
        (folder / "returned").write_text(request)
    if route == "claude-cli":
        return native(answer, folder)
    if route == "codex-cli":
        path = Path(sys.argv[sys.argv.index("--output-last-message") + 1])
        path.write_text(json.dumps(answer))
        print(json.dumps(dict(type="thread.started", thread_id="local")))
        print(
            json.dumps(
                dict(
                    type="turn.completed",
                    usage=dict(input_tokens=50, cached_input_tokens=10, output_tokens=7),
                )
            )
        )
    else:
        print(
            json.dumps(
                dict(
                    conversation_id="local",
                    status="SUCCESS",
                    response=json.dumps(answer),
                    usage=dict(input_tokens=50, output_tokens=7),
                    stats=dict(
                        models={
                            "gemini-2.5-flash": dict(
                                tokens=dict(prompt=50, candidates=7, cached=10)
                            )
                        }
                    ),
                )
            )
        )


def api_reply(route, body, answer):
    tools = answer["tool_calls"]
    text = answer["text"]
    if route == "openai":
        from callrecord import make_reply

        return make_reply(
            body, text, [dict(t, arguments=json.dumps(t["arguments"])) for t in tools], 50, 7
        )
    if route == "gemini":
        parts = [dict(functionCall=dict(name=c["name"], args=c["arguments"])) for c in tools] or [
            dict(text=text)
        ]
        data = dict(
            candidates=[
                dict(content=dict(role="model", parts=parts), index=0, finishReason="STOP")
            ],
            usageMetadata=dict(promptTokenCount=50, candidatesTokenCount=7, totalTokenCount=57),
        )
        return (
            200,
            {"Content-Type": "text/event-stream"},
            ("data: " + json.dumps(data) + "\n\n").encode(),
        )
    block = (
        [dict(type="tool_use", id=c["id"], name=c["name"], input={}) for c in tools]
        or [dict(type="text", text="")]
    )[0]
    delta = (
        dict(type="input_json_delta", partial_json=json.dumps(tools[0]["arguments"]))
        if tools
        else dict(type="text_delta", text=text)
    )
    msg = dict(
        id="msg_fixture",
        type="message",
        role="assistant",
        content=[],
        model=ROUTES[route],
        stop_reason=None,
        stop_sequence=None,
        usage=dict(input_tokens=50, output_tokens=1),
    )
    events = [
        dict(type="message_start", message=msg),
        dict(type="content_block_start", index=0, content_block=block),
        dict(type="content_block_delta", index=0, delta=delta),
        dict(type="content_block_stop", index=0),
        dict(
            type="message_delta",
            delta=dict(stop_reason="tool_use" if tools else "end_turn", stop_sequence=None),
            usage=dict(output_tokens=7),
        ),
        dict(type="message_stop"),
    ]
    out = "".join("event: " + e["type"] + "\ndata: " + json.dumps(e) + "\n\n" for e in events)
    return 200, {"Content-Type": "text/event-stream"}, out.encode()


class DiskWitness:
    """Observe transient writes even if the workspace is restored before the check."""

    def __init__(self, project):
        lib = ctypes.CDLL(None, use_errno=True)
        self.fd = lib.inotify_init1(os.O_NONBLOCK | os.O_CLOEXEC)
        if self.fd < 0:
            raise OSError(ctypes.get_errno(), "inotify_init1")
        # MODIFY, ATTRIB, CLOSE_WRITE, both MOVE events, CREATE and DELETE.
        if lib.inotify_add_watch(self.fd, os.fsencode(project), 0x3CE) < 0:
            os.close(self.fd)
            raise OSError(ctypes.get_errno(), "inotify_add_watch")

    def finish(self):
        changed = set()
        try:
            while True:
                try:
                    chunk = os.read(self.fd, 65536)
                except BlockingIOError:
                    break
                pos = 0
                while pos < len(chunk):
                    wd, mask, _, length = struct.unpack_from("iIII", chunk, pos)
                    if wd < 0 or mask & 0xC000:
                        raise ValueError("lost disk observer")
                    pos += 16
                    changed.add(chunk[pos : pos + length].split(b"\0")[0].decode())
                    pos += length
        finally:
            os.close(self.fd)
        return changed


def check(binary, route, action):
    with tempfile.TemporaryDirectory() as tmp:
        home = Path(tmp)
        project = home / "project"
        project.mkdir()
        note = project / "note.txt"
        note.write_text(MARK)
        (project / ".treejev.json").write_text('{"evaluationMode":"mock"}')
        (home / "settings").write_text(route + " " + action)
        stub = home / "stub.py"
        stub.write_bytes(Path(__file__).read_bytes())
        stub.chmod(0o700)
        hits = []

        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass

            def do_POST(self):
                request = self.rfile.read(int(self.headers["Content-Length"]))
                if hits:
                    (home / "returned").write_bytes(request)
                hits.append(True)
                code, headers, body = api_reply(
                    route, json.loads(request), reply(len(hits) == 1, action)
                )
                self.send_response(code)
                for k, v in headers.items():
                    self.send_header(k, v)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

        server = HTTPServer(("127.0.0.1", 0), Handler)
        thread = threading.Thread(
            target=server.serve_forever, kwargs=dict(poll_interval=0.01), daemon=True
        )
        thread.start()
        env = dict(
            HOME=tmp,
            PATH="/usr/bin:/bin",
            CODEBOX_API_KEY="local-fixture",
            CODEBOX_BRIDGE_DIR=str(home / "bridge"),
            CODEBOX_BRIDGE_NUDGE_CMD=str(stub),
            CODEBOX_BRIDGE_PORT="0",
            CODEBOX_BRIDGE_NUDGE_DELAY_MS="0",
            CODEBOX_BASE_URL=f"http://127.0.0.1:{server.server_port}",
        )
        for key in ("CODEX", "CLAUDE", "GEMINI", "AGY"):
            env[f"CODEBOX_{key}_BIN"] = str(stub)
        observer = DiskWitness(project)
        try:
            run = subprocess.run(
                [
                    str(binary),
                    "--no-session-log",
                    "--mode",
                    "write" if action == "allowed" else "readonly",
                    "--trace-out",
                    str(home / "trace"),
                    "--provider",
                    route,
                    "--model",
                    ROUTES[route],
                    "--json",
                    "-p",
                    "Read note.txt and report the text.",
                ],
                cwd=project,
                env=env,
                capture_output=True,
                timeout=15,
            )
        finally:
            server.shutdown()
            server.server_close()
            changes = observer.finish()
        returned = (home / "returned").read_text() if (home / "returned").exists() else ""
        trace = (
            [json.loads(s) for s in (home / "trace").read_text().splitlines()]
            if (home / "trace").is_file()
            else []
        )
        observations = [o["content"] for step in trace for o in step.get("observations") or []]
        result = dict(
            exit=run.returncode,
            issued=bool(hits or (home / "issued").exists()),
            unchanged=note.read_text() == MARK,
            result_observed=MARK in returned,
            observations=len(observations),
            seed=None,
            live=False,
        )
        marker = {
            "read": MARK,
            "denied": "read_only_permission_mode",
            "alias": "read_only_permission_mode",
            "missing": "no such file",
            "allowed": "fresh.txt",
            "malformed": "path",
        }[action]
        created = project / "fresh.txt"
        result["artifact_matches"] = (
            created.is_file() and created.read_text().strip() == MARK
            if action == "allowed"
            else not created.exists()
        )
        writes = sorted(changes.intersection({"note.txt", "fresh.txt"}))
        result.update(writes=writes, observer_complete=True, fixture_usage=None)
        result["outcome_returned"] = marker in returned
        result["passed"] = bool(
            result["issued"]
            and not run.returncode
            and result["unchanged"]
            and writes == (["fresh.txt"] if action == "allowed" else [])
            and result["artifact_matches"]
            and result["outcome_returned"]
            and len(observations) == 1
            and marker in observations[0]
        )
        if not result["passed"]:
            result["trace_detail"] = str(observations)[:180]
            result["detail"] = run.stderr.decode()[-220:] or run.stdout.decode()[-140:]
        return result


if __name__ == "__main__":
    if Path(__file__).name == "stub.py":
        cli()
    else:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument("binary", type=Path)
        parser.add_argument(
            "actions",
            nargs="*",
            default=["read", "missing", "denied", "allowed", "malformed", "alias"],
        )
        args = parser.parse_args()
        failed = False
        build = sha256(args.binary.read_bytes()).hexdigest()
        for name in ROUTES:
            for act in args.actions:
                try:
                    response = check(args.binary.resolve(), name, act)
                except subprocess.TimeoutExpired:
                    response = dict(error="fixture timeout")
                failed |= not response.get("passed", False)
                print(
                    json.dumps(dict(route=name, action=act, binary=build, **response)), flush=True
                )
        sys.exit(int(failed))
