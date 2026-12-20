"""Regressions for the state-aware CLI record and the exact sign-test stop."""

import argparse
import json

import pytest

import reach
from eval_suite import campaign


def test_first_empty_order_is_not_a_kernel_turn(tmp_path):
    slot = dict(task="repair", key="repair.0.A", arm="A", calls=3, status="pass", passed=True)
    trial = tmp_path / "trials" / slot["key"]
    trial.mkdir(parents=True)
    campaign.write(tmp_path / "plan.json", dict(delivery="state-aware", tasks=[dict(id="repair")]))
    campaign.write(tmp_path / "ledger.json", [slot])
    for i in range(3):
        campaign.write(trial / f"cli-{i}.json", dict(repair_state=dict(correction=i == 1)))
    usage = dict(provider_prompt_tokens=1, provider_completion_tokens=2, cached_input=0, seconds=1)
    (trial / "usage.jsonl").write_text((json.dumps(usage) + "\n") * 3)
    edit = dict(name="edit_file", id="1")
    check = dict(name="run_shell", id="2", arguments=dict(command="sh check.sh"))
    reply = dict(source="agent", tool_calls=[edit, check],
                 observations=[dict(call_id="2", content="example completed\n[exit code 0]")])
    (trial / "trace.jsonl").write_text(json.dumps(reply) + '\n{"source":"agent"}\n')
    reach.bank(tmp_path, tmp_path / "bank.json")
    run, = campaign.read(tmp_path / "bank.json")["runs"]
    assert run["after"] == ["no_tool_call", "edit_public_pass_clean", "no_tool_call"]
    assert run["tokens"] == [3, 3, 3]
    campaign.write(trial / "cli-1.json", dict(repair_state=dict(correction=False)))
    with pytest.raises(ValueError, match="unaligned call trace"):
        reach.bank(tmp_path, tmp_path / "bad.json")


@pytest.mark.parametrize("failure,expected", [(True, "invalid"), (False, "hold")])
def test_a_broken_step_is_distinct_from_sign_test_futility(tmp_path, failure, expected):
    runs = {str(i): dict(key=str(i), task=str(i), passed=False, after=["edit_public_fail"]) for i in range(6)}
    rows = [(r, None, None, 0) for r in runs.values()]
    replay = tmp_path / "replay.json"
    campaign.write(replay, dict(rows=[dict(key=k, at=1) for k in runs]))
    args = argparse.Namespace(sequential=replay, seed=3, early_accept=False, calibration=None,
                              allowances="fixed", gain=2, alpha=0.05, decisions=1, area_loss=2, protected_losses=0)

    def outcome(item):
        return dict(key=item[0]["key"], error="missing receipt" if failure else None, status="fail")

    result, stop = reach.sequential(args, rows, runs, outcome, "fixture")
    assert stop["decision"] == expected
    assert len(result) == (1 if failure else 2)
    if failure:
        with pytest.raises(ValueError, match="invalid continuation"):
            reach.judge(args, runs, dict(rows=result, stop=stop))
    else:
        assert reach.sign_p(5, 0) <= 0.05 < reach.sign_p(4, 0)
