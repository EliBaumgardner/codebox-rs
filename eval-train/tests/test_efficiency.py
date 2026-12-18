"""Pilot mechanics, with no provider access."""

import json
from itertools import permutations
import pytest
from efficiency import context as x, run, prepare, audit
from luna import cli_host
from paired.delivery import request_state

BODY = "int counter;\n" * 30
TEXT = (
    '[TOOL_CALL id=one name=read] {"path":"a.hpp"}\n[TOOL_RESULT id=one name=read status=OK]\n'
    + BODY
    + "\n[/TOOL_RESULT]"
)
FILES = {"a.hpp": BODY}


def test_cli_read_references_are_exact():
    assert BODY not in x.shared_cli(TEXT, FILES)
    for f in [{}, {"a.hpp": "new"}, {"b.hpp": BODY}]:
        assert x.shared_cli(TEXT, f) == TEXT
    for t in [
        TEXT.replace("OK", "ERROR"),
        TEXT.replace('"}', '","offset":0}'),
        TEXT.replace(BODY, BODY[:190]),
    ]:
        assert x.shared_cli(t, FILES) == t


def test_local_read_retains_an_authoritative_copy():
    call = dict(
        role="assistant",
        tool_calls=[
            dict(id="x", function=dict(name="read", arguments='{"path":"a.hpp"}'))
        ],
    )
    result = dict(role="tool", tool_call_id="x", content=BODY)
    read = [call, result]
    assert x.shared_local(read, FILES) == read
    assert x.shared_local(read * 2, FILES)[1] != result
    assert x.shared_local(read * 2, FILES)[-1] == result
    for mid in [
        dict(role="user", content="followup"),
        dict(role="assistant", tool_calls=[dict(id="y", function=dict(name="edit"))]),
    ]:
        a = read + [mid] + read
        assert x.shared_local(a, FILES) == a
    assert x.shared_local(read * 2, {}) == read * 2


def test_single_protocol_preserves_permissions_and_correction():
    req = dict(
        prompt="## Workspace Tools\nline\nline\nline\n- load_tools() only\n\nrequest",
        files=FILES,
        repair_state=request_state(FILES, list(FILES), FILES, 1, True),
    )
    a, s = cli_host.worker_prompt(req)
    b, t = cli_host.worker_prompt(dict(req, pilot="order"))
    assert (
        s == t
        and "request" in b
        and "## Workspace Tools" in a
        and "## Workspace Tools" not in b
    )
    assert (
        "no edit" in b
        and "load_tools" in b
        and "edit" not in json.loads(b.split("\n")[-1])["permitted_operations"]
    )


def test_stop_and_audit(tmp_path):
    slot = dict(key="probe.control", arm="control", task="probe")
    assert run.replay(tmp_path, "local", slot, {}, set())["status"] == "interrupted"
    for status in ["invalid", "timeout", "interrupted", "violation"]:
        assert run.stop([dict(slot, status=status, tokens=None)], "local")
    assert run.stop([dict(slot, status="pass", tokens=200001)], "luna")
    r = dict(task="one", tokens=500, status="missing_edit", edits=[])
    assert not run.stop([r], "local") and run.stop([r, r], "local")
    assert run.stop([dict(r, task="probe")], "local")
    assert audit.credits(2432964, 4438845, 164115) == pytest.approx(9.24355875)
    with pytest.raises(ValueError):
        audit.credits(-1, 0, 0)


def test_pilot_schedule():
    tasks = [dict(id=str(i)) for i in range(6)]
    seq = prepare.schedule(tasks, 1, "luna")
    assert len(seq) == len({s["key"] for s in seq}) == 21
    assert set(
        tuple(s["arm"] for s in seq if s["task"] == str(i)) for i in range(6)
    ) == set(permutations(prepare.ARMS["luna"]))
    assert len(prepare.schedule(tasks, 1, "local")) == 13


def test_disconnect_never_reissues_reservation(tmp_path, monkeypatch):
    from eval_suite import campaign as c, workers

    slot = dict(key="one.control", task="one", arm="control")
    folder = tmp_path / "case"
    folder.mkdir()
    t = dict(folder=str(folder), sha256=c.fingerprint(workers.files(folder)))
    m = dict(schedule=[slot], raw_reference=4200000)
    monkeypatch.setattr(run, "frozen", lambda *_: ({}, m, {"one": t}))
    calls = []

    def broken(*args):
        calls.append(1)
        raise EOFError("lost host")

    monkeypatch.setattr(run.transport, "luna", broken)
    for _ in range(2):
        run.drive(tmp_path, "luna", None, {})
        assert c.read(tmp_path / "luna/status.json")["state"] == "held"
    assert calls == [1]
    assert not (tmp_path / "local").exists()
    with pytest.raises(ValueError):
        c.lock(tmp_path / "luna/manifest.json", dict(m, changed=True))


def test_bad_accounting_and_isolation(tmp_path):
    from eval_suite import campaign as c

    with pytest.raises(ValueError):
        audit.measure(tmp_path, "local", dict(calls=1, tokens=1), set())
    m = dict(schedule=[dict(key="p")], raw_reference=None)
    run.save(tmp_path / "local", m, [], "running")
    run.save(tmp_path / "luna", dict(m, schedule=[]), [], "complete")
    assert c.read(tmp_path / "luna/status.json")["state"] == "complete"
    assert c.read(tmp_path / "local/status.json")["next"]["key"] == "p"
    c.write(tmp_path / "disagreement.json", {})
    with pytest.raises(ValueError, match="unstable"):
        audit.validate({}, tmp_path, "luna", dict(status="pass", passed=True), set())


def test_same_lock_excludes_competing_process(tmp_path):
    import fcntl

    with (tmp_path / "lock").open("a") as first, (tmp_path / "lock").open("a") as other:
        fcntl.flock(first, fcntl.LOCK_EX | fcntl.LOCK_NB)
        with pytest.raises(BlockingIOError):
            fcntl.flock(other, fcntl.LOCK_EX | fcntl.LOCK_NB)


def test_aggregate_counts_all_attempts_without_treating_unknown_as_free():
    from efficiency_report import aggregate, eligible

    r = dict(
        fresh=10,
        output=3,
        tokens=13,
        calls=1,
        changed_prompts=0,
        removed=0,
        model_seconds=2,
        seconds=3,
        reads=0,
        after_hold=0,
        restarts=0,
        length=0,
        tools_before_edit=0,
        commentary=0,
        other_cli_actions=0,
        cached=0,
        credits=0.25,
        status="pass",
        passed=True,
        handoff="answered",
    )
    missing = dict(r, status="missing_edit", passed=False)
    a = aggregate([r, missing], "luna")
    assert (a["per_pass"], a["raw_per_pass"], a["answers"]) == (0.5, 26, 1)
    assert aggregate([r, dict(status="timeout")], "local")["per_pass"] is None
    assert aggregate([missing], "local")["per_pass"] is None
    assert eligible(a, a, True) == "No measured intervention"


def test_precision_keeps_unidentifiable_draws():
    from efficiency_precision import resample, combine

    assert combine([((1, 1, 1), (2, 1, 1))]) == (2, 0)
    pairs = [((1, 1, 1), (2, 0, 1))]
    result = resample(pairs, 1, 1, draws=10)
    assert result["cost_ratio"] == dict(unknown=10, lo=None, hi=None)
    assert result["accuracy_delta"]["hi"] == -1


def test_launcher_fails_closed_on_quota_and_uses_only_fixed_folder():
    import drive_efficiency as d

    paid = dict(
        primary=dict(windowDurationMins=10080, usedPercent=49),
        credits=dict(hasCredits=True, balance="10"),
    )
    with pytest.raises(ValueError):
        d.check_allowance(paid)
    free = dict(paid, credits=dict(hasCredits=False, balance="0"))
    assert d.check_allowance(free) == [(10080, 49)]
    with pytest.raises(ValueError):
        d.check_allowance(dict(free, primary=dict(usedPercent=100)))
    with pytest.raises(ValueError):
        d.remote("host", "/tmp/unsafe", [])
    with pytest.raises(ValueError):
        d.remote("-v", "/home/evaluator/runs/snapshot", [])


def test_actual_stop_gate_and_context_restart_counters(tmp_path):
    from efficiency_report import extras
    from eval_suite.campaign import write

    events = [
        dict(source="agent", extra={"stop_gate": {"held": True}}),
        dict(source="system", extra={"context_restart": True}),
        dict(source="agent", extra={"unanswered": "Length"}),
    ]
    (tmp_path / "trace.jsonl").write_text("\n".join(map(json.dumps, events)))
    (tmp_path / "verifier.log").write_text("example completed")
    write(tmp_path / "output.jsonl", dict(policy={}, guardrail_interventions=1))
    a = extras(tmp_path)
    assert (a["restarts"], a["length"], a["after_hold"], a["visible"]) == (
        1,
        1,
        1,
        True,
    )


def test_reference_budget_and_diagnostic_only_decisions():
    from efficiency_report import eligible

    row = dict(status="pass", tokens=200000, task="task", edits=["a"])
    assert run.stop([row] * 21, "luna") == "reference hold"
    ok = dict(
        invalid=0,
        per_pass=2,
        changed_prompts=1,
        passed=4,
        answers=4,
        missing=0,
        median=20,
        tail=30,
    )
    assert (
        eligible(ok, dict(ok, per_pass=1, passed=3), True) == "Quality or delivery hold"
    )
    assert eligible(ok, dict(ok, per_pass=1, tail=35), True) == "Timing review"
    assert eligible(ok, dict(ok, per_pass=1), True) == "Diagnostic lead only"
    assert eligible(ok, dict(ok, per_pass=1), False) == "Incomplete evidence"


def test_production_contract_preserved_by_shared_arm(tmp_path):
    from efficiency.transport import PilotBroker

    req = dict(
        mode="codebox",
        files=FILES,
        repair_state=request_state(FILES, list(FILES), FILES, 1),
        prompt="## Workspace Tools\nline\nline\nline\n- read(path) full\n\n" + TEXT,
    )

    class Stub:
        def call(self, payload, left, check):
            after, spec = cli_host.worker_prompt(payload)
            assert payload["files"] == FILES and BODY not in payload["prompt"]
            assert spec == cli_host.worker_prompt(req)[1]
            return dict(
                protocol_sha256=x.digest(after),
                repair_state=payload["repair_state"],
                catalog=["read"],
            )

    result = PilotBroker(Stub(), "shared", tmp_path).call(req, 10, None)
    assert "error" not in result and BODY in req["prompt"]
    assert json.loads((tmp_path / "step-0.json").read_text())["saved_bytes"] > 0


def test_pilot_prohibits_stale_or_changed_files():
    original = [
        {
            "role": "assistant",
            "tool_calls": [
                {
                    "id": "r",
                    "function": {"name": "read_file", "arguments": dict(path="a.hpp")},
                }
            ],
        },
        dict(role="tool", tool_call_id="r", content=BODY),
    ]
    for files in ({"a.hpp": BODY + "new text"}, {"renamed.hpp": BODY}, {}):
        assert x.shared_local(original * 2, files) == original * 2


def test_empty_report_pilot_does_not_bootstrap():
    from efficiency_precision import pilot

    assert pilot(dict(state="held"), "luna") == dict(status="incomplete")
