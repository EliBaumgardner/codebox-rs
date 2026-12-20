"""Situation rules as the proposal surface (rrsi/rules.py)."""

import json

import pytest
from rrsi import rules


def run(task, after, passed):
    return dict(task=task, after=after, passed=passed)


RUNS = [
    run("a", ["edit_public_pass_clean", "no_tool_call"], False),
    run("b", ["edit_public_pass_clean", "no_tool_call"], True),
    run("c", ["edit_public_fail", "edit_public_pass_clean", "no_tool_call"], False),
    run("d", ["no_tool_call"], False),
    # A situation that ends the run is followed by no request: no rule can act there.
    run("e", ["edit_public_fail"], False),
]


def test_evidence_counts_only_situations_followed_by_another_request():
    facts = rules.evidence(RUNS)
    by = {x["situation"]: x for x in facts["situations"]}
    assert by["edit_public_pass_clean"]["runs_a_rule_reaches"] == 3
    assert by["edit_public_pass_clean"]["stored_failures_in_reach"] == 2
    assert by["edit_public_fail"]["runs_a_rule_reaches"] == 1
    assert by["edit_public_pass_finding"]["runs_a_rule_reaches"] == 0
    assert facts["failures_no_rule_can_reach"] == 2
    assert set(by) == set(rules.SITUATIONS)
    assert by["edit_public_fail"]["unchanged_harness_continued_again"] == "not measured"
    assert by["edit_public_fail"]["best_net_gain_if_every_failure_is_fixed"] is None
    facts = rules.evidence(RUNS, {"edit_public_fail": dict(text="3 of 8 passes failed", pass_loss=0.375),
                                  "edit_public_pass_clean": dict(text="final", pass_loss=0.0)})
    by = {x["situation"]: x for x in facts["situations"]}
    assert by["edit_public_fail"]["unchanged_harness_continued_again"] == "3 of 8 passes failed"
    assert by["edit_public_pass_clean"]["best_net_gain_if_every_failure_is_fixed"] == 2


def test_a_situation_that_chance_losses_put_out_of_reach_is_refused():
    many = RUNS + [run("f", ["edit_public_fail", "no_tool_call"], False) for _ in range(5)] + \
        [run("g", ["edit_public_fail", "no_tool_call"], True) for _ in range(8)]
    facts = rules.evidence(many, {"edit_public_fail": dict(text="t", pass_loss=0.375)})
    with pytest.raises(ValueError, match="net gain of 3.0"):
        rules.check(body(situation="edit_public_fail"), facts, [], need=6)


def body(**kw):
    out = dict(situation="edit_public_pass_clean",
               message="Before the closing report, reread the request and confirm every stated behaviour is handled.",
               mechanism="m", prediction="p", alternative="a", falsifier="f", risk="r")
    out.update(kw)
    return out


def test_a_valid_rule_becomes_one_profile_line_the_harness_parses():
    facts = rules.evidence(RUNS)
    rule = rules.check(body(), facts, [], need=2)
    line = rules.profile(rule)
    assert line.startswith('when.edit_public_pass_clean = "Before the closing') and line.endswith('"\n')
    assert line.count('"') == 2


@pytest.mark.parametrize("change,reason", [
    (dict(situation="edit_public_fail"), "reaches 1 stored failures"),
    (dict(message=""), "empty"),
    (dict(message="Say \"done\"."), "double quotes"),
    (dict(message="Line one.\nLine two."), "one line"),
    (dict(message="Run the hidden tests first."), "grading"),
    (dict(message="x" * 601), "limit"),
    (dict(message="Check bank_scan before reporting."), "project-specific"),
])
def test_an_unusable_rule_is_refused_with_a_reason_the_proposer_can_act_on(change, reason):
    facts = rules.evidence(RUNS)
    with pytest.raises(ValueError, match=reason):
        rules.check(body(**change), facts, [], need=2, blocked=["bank_scan"])


def test_a_rejected_rule_for_the_same_situation_is_not_proposed_again():
    facts = rules.evidence(RUNS)
    old = dict(situation="edit_public_pass_clean", reason="no gain",
               message="Before the closing report, reread the request and confirm every stated behaviour is handled now.")
    with pytest.raises(ValueError, match="repeats"):
        rules.check(body(), facts, [old], need=2)
    assert rules.check(body(situation="edit_public_pass_clean"), facts, [dict(old, situation="edit_public_fail")], need=2)


def test_the_request_lists_situations_in_the_schema_and_returns_feedback():
    facts = rules.evidence(RUNS)
    req = rules.request(facts, [dict(situation="edit_public_fail", message="m", reason="r", extra=1)], 6,
                        feedback="the message refers to grading")
    assert req["mode"] == "proposal" and req["files"] == {}
    assert req["schema"]["properties"]["situation"]["enum"] == sorted(rules.SITUATIONS)
    data = json.loads(req["prompt"][req["prompt"].index("{"):])
    assert data["your_last_answer_was_rejected"] == "the message refers to grading"
    assert data["rejected"] == [dict(situation="edit_public_fail", message="m", reason="r")]
    assert "at least 6 more" in req["prompt"]


def test_the_driver_returns_the_reason_and_stops_after_the_tries(tmp_path):
    import argparse
    import rule_generation

    facts = tmp_path / "facts.json"
    facts.write_text(json.dumps(rules.evidence(RUNS)))
    answers = [json.dumps(body(before="x")), json.dumps(body(message="Say \"done\".")), json.dumps(body())]
    seen = []

    def ask(req, out, label):
        seen.append(json.loads(req["prompt"][req["prompt"].index("{"):]).get("your_last_answer_was_rejected"))
        return answers[len(seen) - 1], dict(input=1, cached=0, output=1, seconds=0)

    args = argparse.Namespace(out=tmp_path / "p", facts=facts, history=None, blocked=None, need=2, tries=3)
    rule = rule_generation.propose(args, ask)
    assert rule["situation"] == "edit_public_pass_clean"
    assert seen[0] is None and "exactly the fields" in seen[1] and "double quotes" in seen[2]
    assert (tmp_path / "p/profile.toml").read_text().startswith("when.edit_public_pass_clean")
    args.out, answers[2] = tmp_path / "q", "not json"
    seen.clear()
    with pytest.raises(SystemExit, match="no usable rule in 3 calls"):
        rule_generation.propose(args, ask)


def priced(task, after, passed, tokens):
    return dict(task=task, after=after, passed=passed, tokens=tokens)


# Twelve families. Family p0..p3 always passed (protected); in f0..f7 the first run failed. Every run entered
# the clean state after its first reply (500 tokens); its stored later call cost 1,000 tokens.
PRICED = [priced(f"p{t}", ["edit_public_pass_clean", "no_tool_call"], True, [500, 1000]) for t in range(4) for _ in range(2)] + [
    priced(f"f{t}", ["edit_public_pass_clean", "no_tool_call"], i != 0, [500, 1000]) for t in range(8) for i in range(4)]


def test_the_price_of_a_test_counts_failures_protected_passes_and_a_sample_of_the_rest():
    cost = rules.price(PRICED, "edit_public_pass_clean", need=4)
    # 8 failures and 8 protected passes always run; at most all 24 other passes are sampled.
    assert cost["all_reached"] == 40 * 1000
    assert 16 * 1000 <= cost["cheapest_valid"] < cost["all_reached"]
    assert cost["runs_in_cheapest"] == cost["cheapest_valid"] // 1000
    # A situation whose failures cannot reach the needed gain has no valid test at all.
    assert rules.price(PRICED, "edit_public_pass_clean", need=9)["cheapest_valid"] is None


def test_full_pass_coverage_uses_the_unsplit_sign_test():
    runs = [priced(str(t), ["edit_public_pass_clean", "no_tool_call"], t >= 5, [500, 1000])
            for t in range(8)]
    cost = rules.price(runs, "edit_public_pass_clean", need=1)
    assert cost["runs_in_cheapest"] == 8
    assert cost["cheapest_valid"] == cost["all_reached"]
    assert rules.price(runs[1:], "edit_public_pass_clean", need=1)["cheapest_valid"] is None


def test_a_rule_whose_cheapest_test_exceeds_the_ceiling_is_refused():
    facts = rules.evidence(PRICED, need=4)
    row = next(x for x in facts["situations"] if x["situation"] == "edit_public_pass_clean")
    cheapest = row["live_tokens_to_test"]["cheapest_valid"]
    assert rules.check(body(), facts, [], 4, ceiling=cheapest)["situation"] == "edit_public_pass_clean"
    with pytest.raises(ValueError, match="above the budget"):
        rules.check(body(), facts, [], 4, ceiling=cheapest - 1)
    req = rules.request(facts, [], 4, ceiling=cheapest - 1)
    assert "live_tokens_to_test" in req["prompt"] and f"budget for this test is {cheapest - 1} tokens" in req["prompt"]


def test_facts_are_built_from_the_bank_and_the_control(tmp_path):
    import argparse
    import rule_generation

    bank, control, out = tmp_path / "bank.json", tmp_path / "control.json", tmp_path / "facts.json"
    bank.write_text(json.dumps(dict(runs=PRICED)))
    control.write_text(json.dumps(dict(by_situation=dict(edit_public_fail=dict(
        runs=10, stored_pass=8, pass_to_fail=3, fail_to_pass=0)))))
    rule_generation.facts(argparse.Namespace(bank=bank, out=out, need=4, control=control, alpha=0.05))
    by = {x["situation"]: x for x in json.loads(out.read_text())["situations"]}
    assert by["edit_public_pass_clean"]["unchanged_harness_continued_again"] == rule_generation.FINAL
    assert by["edit_public_pass_clean"]["best_net_gain_if_every_failure_is_fixed"] == 8
    assert by["edit_public_fail"]["unchanged_harness_continued_again"].endswith("3 of 8 stored passes failed and 0 of 2 stored failures passed")
