"""CLI control, action envelope, isolation and independent usage checks."""

import json
import shutil
import subprocess
import threading
from queue import Queue

import pytest
from eval_suite import campaign
from luna import cli_host, cli_study, report


def events():
    return {
        "events": [
            dict(type="thread.started", thread_id="trial"),
            dict(
                type="turn.completed",
                usage=dict(input_tokens=110, cached_input_tokens=100, output_tokens=30),
            ),
        ],
        "exit": 0,
    }


def test_single_completed_turn_counts_cache_once():
    record = cli_study.usage(events())
    assert record["provider_prompt_tokens"] + record["provider_completion_tokens"] == 140
    assert record["cached_input"] == 100
    for bad in ("missing", "duplicate", "failed", "invalid_cache"):
        entry = events()
        rows = entry["events"]
        if bad == "missing":
            rows.pop()
        if bad == "duplicate":
            rows.append(rows[-1])
        if bad == "failed":
            rows.append({"type": "turn.failed"})
        if bad == "invalid_cache":
            rows[1]["usage"]["cached_input_tokens"] = 201
        with pytest.raises(ValueError):
            cli_study.usage(entry)


def test_actions_do_not_invent_or_repair_arguments():
    args = {"path": "a.hpp", "content": "int x;\n"}
    raw = json.dumps(
        dict(text="Write.", tool_calls=[dict(name="write", arguments_json=json.dumps(args))])
    )
    assert json.loads(cli_host.decode_action(raw))["tool_calls"] == [
        {"name": "write", "arguments": args}
    ]
    with pytest.raises(ValueError):
        cli_host.decode_action(raw.replace("int x;", 'int x;"'))
    assert cli_host.decode_action('{"text":"Done.","tool_calls":[]}') == "Done."


CATALOG_TOOLS = (
    "- read(path: string) — Read a file\n"
    "- edit(path: string, edits: array) — Edit a file\n"
    "- shell(command: string) — Run a command\n"
)


@pytest.mark.parametrize("notes", [3, 4, 0, 6])
def test_catalog_reads_tools_after_any_number_of_instruction_lines(notes):
    # December 17 builds wrote three lines under the heading, December 19 builds four.
    lines = "".join(f"Instruction line {i}.\n" for i in range(notes))
    prompt = "## System Instructions\nBe careful.\n\n## Workspace Tools\n" + lines + CATALOG_TOOLS + "\n## Conversation\n"
    assert list(cli_host.catalog(prompt)) == ["read", "edit", "shell"]


def test_catalog_with_a_heading_and_no_readable_tools_fails():
    assert cli_host.catalog("No catalog here.\n") == {}
    with pytest.raises(ValueError):
        cli_host.catalog("## Workspace Tools\nUse tools.\n* read(path) — Read\n")


@pytest.mark.parametrize("ok", [False, True])
def test_public_relay_uses_only_named_sources(tmp_path, ok):
    work = tmp_path / "project"
    work.mkdir()
    (work / "visible.hpp").write_text("public")
    (work / "check.sh").write_text(cli_host.public_check(["visible.hpp"]))
    (tmp_path / "hidden.hpp").write_text("private")
    answers = Queue()
    done = threading.Event()
    received = []

    def send(req):
        received.append(req)
        answers.put({"pass": ok, "log": "visible check"})

    thread = threading.Thread(
        target=cli_host.forward_checks, args=(tmp_path, "key", send, answers, done)
    )
    thread.start()
    try:
        result = subprocess.run(
            ["sh", "check.sh"], cwd=work, timeout=5, capture_output=True, text=True
        )
    finally:
        done.set()
        thread.join(2)
    assert received == [dict(key="key", check={"visible.hpp": "public"})]
    assert (result.returncode == 0) == ok
    assert result.stdout.strip() == "visible check"


def test_cli_evidence_requires_matching_raw_counts(tmp_path):
    folder = tmp_path / "task"
    workspace = folder / "workspace"
    workspace.mkdir(parents=True)
    (workspace / "file.hpp").write_text("original")
    task = dict(id="work", folder=str(folder), editable=["file.hpp"])
    slot = dict(task="work", block=0, arm="B", key="work.0.B")
    plan = dict(
        tasks=[task], schedule=[slot], revision="gpt-6-luna", transport="codex-cli", token_cap=None
    )
    dest = tmp_path / "trials" / slot["key"]
    dest.mkdir(parents=True)
    shutil.copytree(workspace, dest / "submission")
    campaign.write(dest / "reservation.json", slot)
    campaign.write(
        dest / "result.json",
        dict(
            **slot,
            revision=plan["revision"],
            calls=1,
            status="missing_edit",
            edits=[],
            passed=False,
            tokens=140,
            observed_tokens=140,
        ),
    )
    raw = events()
    campaign.write(dest / "cli-0.json", raw)
    (dest / "usage.jsonl").write_text(json.dumps(cli_study.usage(raw)) + "\n")
    campaign.write(dest / "receipt.json", report.evidence_hash(dest))
    assert report.ledger(plan, tmp_path)[0]["status"] == "missing_edit"
    raw["events"][-1]["usage"]["input_tokens"] += 1
    campaign.write(dest / "cli-0.json", raw)
    campaign.write(dest / "receipt.json", report.evidence_hash(dest))
    assert report.ledger(plan, tmp_path)[0]["status"] == "invalid"
