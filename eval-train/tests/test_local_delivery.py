"""Local development checks without network access."""

from collections import Counter
import json

import pytest
from efficiency.transport import phase_counts
from local_delivery import TASKS, ARMS, check_probes, measurement, slots


def test_two_balanced_blocks_and_identical_controls():
    jobs = slots()
    assert jobs == slots()
    assert len(set(s["key"] for s in jobs)) == len(jobs) == 48
    for block in (1, 2):
        assert Counter((s["arm"], s["task"]) for s in jobs if s["block"] == block) == {
            (a, t): 1 for a in ARMS for t in TASKS
        }


def test_sse_phase_counts_do_not_retain_text():
    raw = (
        b'data: {"choices":[{"delta":{"reasoning_content":"private"}}]}\n'
        b'data: {"choices":[{"delta":{"tool_calls":[{}]},"finish_reason":"tool_calls"}]}\n'
        b"data: [DONE]\n"
    )
    assert phase_counts(raw) == dict(
        reasoning_chars=7, visible_chars=0, tool_chunks=1, finish="tool_calls"
    )


def test_only_active_verified_probes_allow_scoring():
    def row(limit, chars):
        step = dict(
            reasoning=limit,
            reasoning_chars=chars,
            generated=7,
            output=8,
            tool_chunks=1,
            actions=[dict(name="edit_file")],
        )
        return dict(passed=True, edits=["a.cpp"], metrics=dict(steps=[step]))

    control, smoke = row(None, 13), row(0, 0)
    assert check_probes([control, smoke]) is None
    assert check_probes([control, row(None, 0)])
    assert check_probes([control, row(0, 12)])
    assert check_probes([control, dict(smoke, passed=False)])


def test_rejected_write_is_distinct_from_an_on_disk_change(tmp_path):
    def save(name, obj):
        (tmp_path / name).write_text(json.dumps(obj))

    save(
        "trace.jsonl",
        dict(
            source="agent",
            usage=dict(prompt_tokens=8, completion_tokens=5),
            tool_calls=[dict(id="a", name="edit_file", arguments={})],
            observations=[dict(call_id="a", content="stale")],
            extra=dict(tool_errors=["a"]),
        ),
    )
    save(
        "usage.jsonl",
        dict(
            provider_prompt_tokens=8,
            provider_completion_tokens=5,
            reasoning_effort="xhigh",
            requested_output_tokens=1000,
            reserved_output_tokens=900,
            reasoning_budget_tokens=96,
            omitted_messages=0,
            active_tool_count=10,
        ),
    )
    save("step-0.json", dict(requested=1, requested_reasoning=196, changes=[]))
    save("phase-0.json", dict(received=3))
    row = dict(tokens=13, trace_tokens=13, edits=[], arm="reserve")
    info = measurement(tmp_path, row)
    assert info["first_attempt"] == 3
    assert info["first_diff"] is None
    assert info["steps"][0]["actions"][0]["rejection"] == "stale"
    with pytest.raises(ValueError, match="unplanned"):
        measurement(tmp_path, dict(row, arm="control"))
    with pytest.raises(ValueError, match="accounting"):
        measurement(tmp_path, dict(row, trace_tokens=14))


def test_late_shell_deadline_preserves_submission_time():
    from eval_suite.workers import local_deadlines

    base = dict(shell_timeout=60)
    assert local_deadlines(base, 240, 100) == {"CODEBOX_EVAL_FINISH_BY": "245"}
    assert local_deadlines(dict(base, last_shell_reserve=2), 240, 100) == {
        "CODEBOX_EVAL_FINISH_BY": "303",
        "CODEBOX_EVAL_SHELL_FINISH_BY": "305",
    }
    for invalid in (0, True, -1, 61):
        with pytest.raises(ValueError):
            local_deadlines(dict(base, last_shell_reserve=invalid), 240, 100)


def test_increased_delivery_is_insufficient_when_bad_edits_increase():
    from local_delivery_report import assess

    control = dict(
        passes=1,
        wrong=0,
        missing=2,
        answered_passes=1,
        tokens=500,
        latency={"p95": 14},
        families={"a": ["pass"], "b": ["missing_edit"] * 2},
    )
    changed = dict(
        control,
        passes=2,
        wrong=1,
        missing=0,
        families={"a": ["fail"], "b": ["pass", "pass"]},
    )
    assert assess(changed, control) == {
        "lost_families": ["a"],
        "unmet": ["retain_families", "wrong"],
    }


def test_conditional_correction_keeps_the_original_clock_until_a_diff():
    from eval_suite.workers import local_deadlines

    config = dict(model="coder", image="test", objective="local_accuracy",
                  shell_timeout=60, correction_files=["a.cpp", "a.hpp"])
    limits = local_deadlines(config, 240, 100)
    assert limits["CODEBOX_EVAL_FINISH_BY"] == "245"
    assert limits["CODEBOX_EVAL_SHELL_FINISH_BY"] == "305"
    assert json.loads(limits["CODEBOX_EVAL_CORRECTION_FILES"]) == dict(
        editable=["a.cpp", "a.hpp"], recheck_seconds=2)
    for changes in (dict(last_shell_reserve=2), dict(image=None), dict(model="other"),
                    dict(correction_files=[]), dict(correction_files=["../a.cpp"]),
                    dict(correction_files=["check.sh"])):
        with pytest.raises(ValueError):
            local_deadlines(dict(config, **changes), 240, 100)


def test_delivery_probe_requests_a_separate_read_before_the_first_edit(tmp_path):
    from local_delivery import delivery_probe

    probe = delivery_probe(tmp_path / "unscored")
    assert probe["id"] == "probe" and probe["id"] not in TASKS
    assert probe["prompt"].startswith("First call the read tool on answer.hpp")
    assert "wait for its result before editing" in probe["prompt"]
    assert "Fix twice(int n)" in probe["prompt"]


def test_focused_comparison_uses_the_same_804_profile_and_a_distinct_build(tmp_path):
    from local_delivery import configure_focused
    from eval_suite import campaign as c

    for name in ("current", "reference"):
        path = tmp_path / name
        path.write_text(name)
        path.chmod(0o700)
    profile = tmp_path / "edit.toml"
    profile.write_text("edit_reserve_tokens = 804\n")

    def setup():
        return dict(control=c._arm(tmp_path, dict(binary="current")),
                    reserve=c._arm(tmp_path, dict(binary="current", profile="edit.toml")))

    paths = setup()
    schedule = configure_focused(paths, tmp_path / "reference")
    assert len(schedule) == 24 and {s["arm"] for s in schedule} == {"control", "checked"}
    assert paths["control"]["profile_sha256"] == paths["checked"]["profile_sha256"]
    assert paths["control"]["sha256"] != paths["checked"]["sha256"]
    assert "profile" not in paths["plain"]
    with pytest.raises(ValueError):
        configure_focused(setup(), tmp_path / "current")


def test_required_edit_profile_and_protected_public_context():
    import tomllib
    from pathlib import Path
    from eval_suite.workers import local_deadlines

    p = Path(__file__).resolve().parents[1] / "turn_profiles" / "required-edit.toml"
    assert tomllib.loads(p.read_text()) == {"edit_reserve_tokens": 804, "require_edit": True}
    cfg = dict(model="coder", image="test", objective="local_accuracy",
               shell_timeout=60, correction_files=["bridge.hpp", "convert.cpp"],
               public_support=["check.sh", "context.hpp", "example.cpp"])
    limits = local_deadlines(cfg, 240, 100)
    contract = json.loads(limits["CODEBOX_EVAL_CORRECTION_FILES"])
    assert contract["editable"] == cfg["correction_files"]
    assert contract["support"] == cfg["public_support"]
    assert limits["CODEBOX_EVAL_FINISH_BY"] == "245"


@pytest.mark.parametrize("first,second,expected", [
    ("example_timeout", "example_timeout", "fail"),
    ("hidden_timeout", "hidden_timeout", "fail"),
    ("example_timeout", "hidden_timeout", "invalid"),
    ("example_timeout", "pass", "invalid"),
    ("fail", "example_timeout", "invalid"),
    ("invalid", None, "invalid"),
])
def test_only_repeated_same_phase_timeout_counts_as_failure(
    tmp_path, monkeypatch, first, second, expected
):
    from luna import controller
    from eval_suite import workers

    edits = ["code.hpp"]
    monkeypatch.setattr(workers, "verify", lambda *args: (first, edits))
    calls = []
    def repeat(*args):
        calls.append(1)
        return second
    monkeypatch.setattr(workers, "grade", repeat)
    result, changes = controller.grade(
        dict(panel_test_seconds=60), dict(editable=edits), tmp_path, {}, tmp_path
    )
    assert result == expected and changes == edits
    assert len(calls) == int(second is not None)
    receipt = tmp_path / "timeout.json"
    if expected == "fail":
        assert json.loads(receipt.read_text()) == dict(stage=first, seconds=60, confirmations=2)
    else:
        assert not receipt.exists()


def test_panel_bounds_only_the_program_and_preserves_test_exit(tmp_path):
    import shutil
    import subprocess
    from eval_suite.workers import _bound_panel_tests

    if not shutil.which("timeout"):
        pytest.skip("requires the Linux worker's timeout utility")
    public = tmp_path / "check.sh"
    hidden = tmp_path / "grade.sh"
    for script in (public, hidden):
        script.write_text('set -eu\ntmp=.\n"$tmp/test" > "$tmp/output"\n')
    _bound_panel_tests(tmp_path, 1)
    exe = tmp_path / "test"
    for body, expected in [
        ("exit 0", (0, 0)), ("exit 124", (1, 1)), ("while :; do :; done", (81, 82))
    ]:
        exe.write_text("#!/bin/sh\n" + body + "\n")
        exe.chmod(0o700)
        assert tuple(subprocess.run(["sh", script], cwd=tmp_path, timeout=6).returncode
                     for script in (public, hidden)) == expected
    with pytest.raises(ValueError, match="launcher"):
        _bound_panel_tests(tmp_path, 1)


def test_zero_reasoning_is_scoped_to_required_reads_and_one_cutoff(tmp_path):
    def trial(tools, finishes):
        trace, usage = [], []
        for i, (forced, finish) in enumerate(zip(tools, finishes, strict=True)):
            cap = 196 if not i and finish == "length" else 0
            trace.append(dict(source="agent", usage=dict(prompt_tokens=2, completion_tokens=1)))
            usage.append(dict(provider_prompt_tokens=2, provider_completion_tokens=1,
                              reasoning_effort="xhigh", requested_output_tokens=1000,
                              reserved_output_tokens=1000, reasoning_budget_tokens=cap,
                              active_tool_count=1, omitted_messages=0, latency_ms=1))
            (tmp_path / f"step-{i}.json").write_text(json.dumps(dict(
                requested=i, requested_reasoning=cap, changes=[], forced_tools=forced)))
            (tmp_path / f"phase-{i}.json").write_text(json.dumps(dict(
                received=i+1, finish=finish, tool_chunks=1)))
        for name, rows in (("trace",trace), ("usage",usage)):
            (tmp_path / f"{name}.jsonl").write_text("\n".join(map(json.dumps, rows)))
        return measurement(tmp_path, dict(tokens=3*len(trace), trace_tokens=3*len(trace),
                                           edits=[], arm="checked"), "required")
    assert trial([["read"]], ["tool_calls"])["changed_calls"] == 1
    with pytest.raises(ValueError, match="ceiling"):
        trial([["edit"]], ["stop"])
    with pytest.raises(ValueError, match="ceiling"):
        trial([["edit"], ["edit"], ["edit"]], ["length", "length", "stop"])
    assert trial([["edit"], ["edit", "write"]], ["length", "stop"])["cutoff_recovery"]


def test_matched_losses_survive_equal_totals():
    from local_delivery_report import matched_results

    rows = [dict(
        block=block, task="case", arm=arm, key=f"{block}.{arm}",
        passed=block == win, delivery=dict(verified_delivery=block == win and arm != "checked")
    ) for arm, win in [("control", 1), ("copy", 2), ("checked", 2)] for block in [1, 2]]
    result = matched_results(rows)
    assert result["control_vs_copy"]["functional_losses"] == ["2.control"]
    assert result["checked_vs_control"]["functional_losses"] == ["1.checked"]
    assert result["checked_vs_copy"]["verified_losses"] == ["2.checked"]
    with pytest.raises(ValueError, match="unbalanced"):
        matched_results(rows[:-1])


@pytest.mark.parametrize("answers,expected", [
    (["single node completed"]*2, "pass"),
    (["single node mismatch"]*2, "single_node_mismatch"),
    (["single node mismatch", "single node completed"], "unresolved_canvas_check"),
    (["compile error"]*2, "unresolved_canvas_check"),
])
def test_local_canvas_verification_preserves_functional_result(tmp_path, monkeypatch, answers, expected):
    from efficiency import verification
    from eval_suite import workers

    results = iter(answers)
    def grade(config, task, tree, log):
        text = next(results)
        log.write_text(text)
        return "pass" if text == "single node completed" else "fail"
    monkeypatch.setattr(workers, "grade", grade)
    (tmp_path / "output.jsonl").write_text(json.dumps(dict(response="Checked the example.")))
    for name in ("verifier.log", "regrade.log"):
        (tmp_path / name).write_text("example completed\ncheck completed\n")
    row = dict(status="pass", edits=["drag.cpp"], handoff="answered")
    result = verification.assess("canvas_move", row, tmp_path, "sha256:" + "0"*64)
    assert result["canvas_check"] == expected
    assert result["functional_grade"] == "pass"
    assert result["verified_delivery"] == (expected == "pass")
    assert result["review_answer"] == (expected != "pass")
