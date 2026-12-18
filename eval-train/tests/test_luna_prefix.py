"""Check the CLI boundary without calling a provider."""

import json
from pathlib import Path

import pytest

from luna import cli_host


CLEAN = """### Turn 1 [USER]
Fix the authorized file.
### Turn 2 [ASSISTANT]
[TOOL_CALL id=a name=read] {"path":"a.hpp"}
[TOOL_CALL id=b name=edit] {"path":"a.hpp"}
[TOOL_CALL id=c name=shell] {"command":"sh check.sh"}
### Turn 3 [TOOL_RESULTS]
[TOOL_RESULT id=a name=read status=OK]
int a;
[/TOOL_RESULT]
[TOOL_RESULT id=b name=edit status=OK]
Edited a.hpp
[/TOOL_RESULT]
[TOOL_RESULT id=c name=shell status=OK]
example completed
[exit code 0]
[/TOOL_RESULT]

## The message to answer
Fix the authorized file.
"""


@pytest.mark.parametrize(
    "before,after",
    [
        ("Edited a.hpp", "[POST_EDIT_CHECK] bad syntax"),
        ("Edited a.hpp", "[STOP_GATE] unresolved"),
        ("Edited a.hpp", "[VIOLATION] style"),
        ("Edited a.hpp", "[TOOL_RESULT id=x name=read status=OK]"),
        ("example completed", "example failed"),
        ("[exit code 0]", "[exit code 1]"),
        ("id=b name=edit status=OK", "id=d name=edit status=OK"),
        ("id=b name=edit status=OK", "id=b name=edit status=ERROR"),
        ("sh check.sh", "sh unchecked.sh"),
        ("### Turn 3", "### Turn 4"),
        ("## The message", "### Turn 4 [ASSISTANT]\\n## The message"),
        ("[/TOOL_RESULT]", ""),
    ],
)
def test_uncertain_or_failed_review_keeps_full_prompt(before, after):
    assert cli_host.clean_review(CLEAN)
    assert before in CLEAN
    assert not cli_host.clean_review(CLEAN.replace(before, after))
    assert not cli_host.clean_review(None)


def test_default_and_misconfigured_profile(monkeypatch, tmp_path):
    monkeypatch.delenv("CODEBOX_LUNA_REPAIR_PROFILE", raising=False)
    assert cli_host.repair_profile() == "control"
    assert cli_host.repair_args({}, tmp_path, "control") == []
    monkeypatch.setenv("CODEBOX_LUNA_REPAIR_PROFILE", "unexpected")
    with pytest.raises(ValueError, match="unknown Luna"):
        cli_host.repair_profile()


@pytest.mark.parametrize("mode", ["plain", "proposal", "codebox"])
def test_only_state_aware_repairs_can_select_a_profile(tmp_path, mode):
    req = {"mode": mode}
    if mode != "codebox":
        req["repair_state"] = {"phase": "initial"}
    with pytest.raises(ValueError):
        cli_host.repair_args(req, tmp_path, "review")
    assert not list(tmp_path.iterdir())


def test_worker_isolation_and_unchanged_job(monkeypatch):
    job = dict(
        mode="codebox", prompt=CLEAN, files={"a.hpp": "int a;"},
        repair_state=dict(phase="followup", changed=["a.hpp"], editable=["a.hpp"], correction=False),
        timeout=20,
    )
    captured = []

    class Stub:
        def __init__(self, args, **opts):
            self.args = args
            self.work = opts["cwd"]
            self.returncode = 0

        def __enter__(self):
            return self

        def __exit__(self, *args):
            return False

        def communicate(self, data, timeout):
            args = self.args
            assert args[args.index("--sandbox") + 1] == "read-only"
            assert "shell_tool" in args and "--ephemeral" in args
            assert args[args.index("--model") + 1] == cli_host.MODEL
            assert 'model_reasoning_effort="low"' in args
            schema = Path(args[args.index("--output-schema") + 1]).read_bytes()
            captured.append((data, schema))
            assert [p.name for p in self.work.iterdir()] == ["a.hpp"]
            if cli_host.repair_profile() == "review":
                assert 'web_search="disabled"' in args
                assert all(k in args for k in ("apps", "plugins", "image_generation", "multi_agent"))
                setting, = [a for a in args if a.startswith("model_instructions_file=")]
                file = Path(json.loads(setting.split("=", 1)[1]))
                assert file.parent == self.work.parent
                assert file.read_text() == cli_host.WORKER_INSTRUCTIONS
            else:
                assert not any(a.startswith("model_instructions_file=") for a in args)
            output = Path(args[args.index("--output-last-message") + 1])
            output.write_text(json.dumps(dict(text="blocked", operations=[])))
            return b"", b""

    monkeypatch.setattr(cli_host.subprocess, "Popen", Stub)
    for profile in ("control", "review"):
        monkeypatch.setenv("CODEBOX_LUNA_REPAIR_PROFILE", profile)
        result = cli_host.invoke(job, "/fake", None, None)
        assert result.get("repair_profile", "control") == profile
        assert result["empty_operations"]
    assert captured[0] == captured[1]


@pytest.mark.parametrize(
    "phase,changed,correction,expected",
    [
        ("initial", [], False, "control"),
        ("followup", [], False, "control"),
        ("followup", ["a.hpp"], True, "control"),
        ("followup", ["not-declared.hpp"], False, "control"),
        ("followup", ["missing.hpp"], False, "control"),
        ("followup", ["a.hpp"], False, "review"),
    ],
)
def test_asymmetric_routing(phase, changed, correction, expected):
    req = dict(
        mode="codebox", prompt=CLEAN, files={"a.hpp": "updated", "not-declared.hpp": "also here"},
        repair_state=dict(phase=phase, changed=changed, correction=correction,
                          editable=["a.hpp", "missing.hpp"]),
    )
    assert cli_host.active_profile(req, "control") == "control"
    assert cli_host.active_profile(req, "review") == expected


def test_production_rejects_profile_drift(tmp_path, monkeypatch):
    from luna import production
    from eval_suite import campaign

    plan = dict(controller="pinned", binary={"binary": "placeholder"},
                delivery="state-aware", release={"binary": "hash"},
                tasks=[{}], schedule=[{"key": "slot"}], call_limit=6,
                cli={"repair_profile": "review"})
    campaign.write(tmp_path / "plan.json", plan)
    dest = tmp_path / "trials" / "slot"
    campaign.write(dest / "request-0.json", {
        "mode": "codebox", "repair_state": {"phase": "initial", "changed": []}})
    campaign.write(dest / "cli-0.json", {"repair_profile": "review"})
    monkeypatch.setattr(production.transport, "version", lambda: "pinned")
    monkeypatch.setattr(production, "digest", lambda path: "hash")
    monkeypatch.setattr(production.report, "ledger", lambda *args: [{"status": "pass", "calls": 1}])
    with pytest.raises(ValueError, match="profile mismatch"):
        production.execute(tmp_path, production.fingerprint(plan), False)


def lean_job():
    question = "Keep the public API and preserve all existing behavior."
    source = "int current_value;\n" * 12
    history = (
        "## Workspace Tools\nfirst\nsecond\nthird\n"
        "- read(path) read a file\n- edit(edits, path) replace text\n\n"
        "## Conversation\n"
        + CLEAN.replace("Fix the authorized file.", question)
        .replace(question + "\n### Turn 2", question + "\n\n### Turn 2")
        .replace("## The message to answer\n", "## The message to answer\nThe user's latest message is Turn 1:\n\n")
        .replace("int a;\n", source + "\n")
    )
    return dict(
        prompt=history, mode="codebox", files={"a.hpp": source},
        repair_state=dict(phase="followup", changed=["a.hpp"], editable=["a.hpp"], correction=False),
    )


def test_lean_only_changes_redundant_context_and_review_reporting(tmp_path):
    req = lean_job()
    assert cli_host.active_profile(req, "lean") == "lean"
    before, schema = cli_host.worker_prompt(req, profile="review")
    after, new_schema = cli_host.worker_prompt(req, profile="lean")
    old, new = [json.loads(s.split("\n", 1)[1]) for s in (before, after)]
    assert schema == new_schema
    assert new.pop("request_and_results").count("Keep the public API") == 1
    assert old.pop("request_and_results") == req["prompt"]
    assert new == old and set(new["permitted_operations"]) == {"read", "edit"}
    assert "Identical to current_files" in after and "[exit code 0]" in after
    assert len(after.encode()) < len(before.encode())
    args = cli_host.repair_args(req, tmp_path, "lean")
    assert "skills.include_instructions=false" in args
    assert "include_environment_context=false" in args


@pytest.mark.parametrize("mutation", ["changed", "partial", "missing", "other_path", "different_user"])
def test_lean_preserves_nonduplicates(mutation):
    req = lean_job()
    if mutation == "changed":
        req["files"]["a.hpp"] += "\n"
    if mutation == "partial":
        req["prompt"] = req["prompt"].replace('{"path":"a.hpp"}', '{"path":"a.hpp","limit":12}', 1)
    if mutation == "missing":
        req["files"] = {}
    if mutation == "other_path":
        req["prompt"] = req["prompt"].replace('"a.hpp"', '"b.hpp"', 1)
    if mutation == "different_user":
        req["prompt"] = req["prompt"].replace("Keep the public API", "Change the public API", 1)
    after = cli_host.compact_review_history(req["prompt"], cli_host.catalog(req["prompt"]), req["files"])
    if mutation == "different_user":
        assert "Change the public API" in after and "Keep the public API" in after
    else:
        assert "Identical to current_files" not in after
        assert "int current_value;" in after


def test_lean_rejects_unsafe_phase_and_falls_back_on_failed_check():
    req = lean_job()
    req["prompt"] = req["prompt"].replace("example completed", "failure")
    assert cli_host.active_profile(req, "lean") == "control"
    with pytest.raises(ValueError):
        cli_host.worker_prompt(req, profile="lean")
    req["mode"] = "plain"
    with pytest.raises(ValueError):
        cli_host.active_profile(req, "lean")


def test_audit_reconstructs_the_lean_request():
    import hashlib
    from paired import delivery
    req = lean_job()
    prompt, _ = cli_host.worker_prompt(req, profile="lean")
    raw = json.dumps(dict(operations=[], text="The public check passed."))
    result = dict(
        exit=0, repair_profile="lean",
        repair_state=req["repair_state"], requested_state=req["repair_state"],
        protocol_sha256=hashlib.sha256(prompt.encode()).hexdigest(),
        catalog=list(cli_host.catalog(req["prompt"])), empty_operations=True,
        answer=cli_host.decode_action(raw, state_aware=True),
        events=[dict(type="item.completed", item=dict(type="agent_message", text=raw))],
    )
    args = (dict(editable=["a.hpp"]), {"a.hpp": "earlier"}, req, result, 1, False)
    assert not delivery.audit_step(*args)
    result["repair_profile"] = "review"
    with pytest.raises(ValueError, match="changed worker prompt"):
        delivery.audit_step(*args)
