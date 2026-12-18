"""Run on the Mac against a disposable PC project. No prompts go to Gemini."""

import json
import os
from pathlib import Path
import re
import shutil
import subprocess as sp
import sys
import tempfile


def answer():
    env = os.environ
    request = json.loads(Path(env["CODEBOX_BRIDGE_REQUEST_FILE"]).read_text())
    turn = env["CODEBOX_BRIDGE_TURN_ID"]
    assert request["turn_id"] == turn
    assert request["reply_url"].startswith(env["CODEBOX_BRIDGE_URL"] + "/turn/")
    reply = {"turn_id": turn, "text": "PC bridge received the sample.", "tool_calls": []}
    if env["REPLY_METHOD"] == "file":
        Path(env["CODEBOX_BRIDGE_RESPONSE_FILE"]).write_text(json.dumps(reply))
        return
    reply["bridge"] = env["CODEBOX_BRIDGE_URL"]
    if env["REPLY_METHOD"] == "chain":
        answer_chain(reply)
        return
    messages = [
        {
            "jsonrpc": "2.0",
            "method": "initialize",
            "params": {"protocolVersion": "2025-06-18"},
            "id": 1,
        },
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
    ]
    for index, data in enumerate([{**reply, "turn_id": "wrong-turn"}, reply], 2):
        messages.append(
            {
                "jsonrpc": "2.0",
                "id": index,
                "method": "tools/call",
                "params": {"name": "submit_reply", "arguments": data},
            }
        )
    result = sp.run(
        [Path.home() / ".local/bin/codebox-bridge-mcp"],
        input="".join(json.dumps(m) + "\n" for m in messages),
        text=True,
        stdout=sp.PIPE,
        stderr=sp.PIPE,
        check=True,
        timeout=20,
    )
    verdict = [
        json.loads(line)["result"]["isError"]
        for line in result.stdout.splitlines()
        if json.loads(line)["id"] in (2, 3)
    ]
    assert verdict == [True, False], verdict


def answer_chain(reply):
    """One nudge answers two turns: the reply tool hands over the turn after the tool run."""
    env = os.environ
    nudged = Path(env["LINK_TEST_NUDGES"])
    nudged.write_text(nudged.read_text() + env["CODEBOX_BRIDGE_TURN_ID"] + "\n")
    server = sp.Popen(
        [Path.home() / ".local/bin/codebox-bridge-mcp"], stdin=sp.PIPE, stdout=sp.PIPE, text=True
    )

    def send(message):
        server.stdin.write(json.dumps(message) + "\n")
        server.stdin.flush()
        return json.loads(server.stdout.readline()) if "id" in message else None

    def submit(index, data):
        message = {
            "jsonrpc": "2.0",
            "id": index,
            "method": "tools/call",
            "params": {"name": "submit_reply", "arguments": data},
        }
        result = send(message)["result"]
        assert result["isError"] is False, result
        return result["content"][0]["text"]

    send({"jsonrpc": "2.0", "method": "initialize", "params": {"protocolVersion": "2025-06-18"}, "id": 1})
    send({"jsonrpc": "2.0", "method": "notifications/initialized"})
    if len(nudged.read_text().splitlines()) == 1:
        call = {"id": "call_1", "name": "read_file", "arguments": {"path": "README.md"}}
        told = submit(2, {**reply, "text": "Reading.", "tool_calls": [call]})
        named = re.search(r"its next turn, (turn-[0-9-]+),", told)
        assert named, "the turn after the tool run was not handed over: " + told
        assert env["CODEBOX_BRIDGE_REQUEST_FILE"] in told, told
        request = json.loads(Path(env["CODEBOX_BRIDGE_REQUEST_FILE"]).read_text())
        assert request["turn_id"] == named[1], (request["turn_id"], named[1])
        reply = {**reply, "turn_id": named[1]}
    submit(3, reply)
    server.stdin.close()


def test_link(project):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        scripts = root / "scripts"
        scripts.mkdir()
        shutil.copy2(Path(__file__).resolve().parents[1] / "codebox-link", scripts)
        command = root / "codebox-neon"
        command.symlink_to(scripts / "codebox-link")
        helper = scripts / "bridge-nudge.sh"
        helper.write_text('#!/bin/sh\nexec python3 "$LINK_TEST" answer\n')
        helper.chmod(0o700)
        nudges = root / "nudges.txt"
        nudges.write_text("")
        for method in ["mcp", "file", "chain"]:
            result = sp.run(
                [
                    command,
                    "--pc-project",
                    project,
                    "--mode",
                    "readonly",
                    "--no-session-log",
                    "-p",
                    "Say hello.",
                ],
                capture_output=True,
                text=True,
                timeout=45,
                env={
                    **os.environ,
                    "LINK_TEST": str(Path(__file__).resolve()),
                    "LINK_TEST_NUDGES": str(nudges),
                    "REPLY_METHOD": method,
                },
            )
            assert result.returncode == 0 and "PC bridge received the sample." in result.stdout, (
                result
            )
            print(method, "passed")


if __name__ == "__main__":
    if sys.argv[1:] == ["answer"]:
        answer()
    else:
        test_link(sys.argv[1])
