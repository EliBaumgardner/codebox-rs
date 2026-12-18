"""Tests for an exposed one-child harness comparison with no acceptance authority."""

from itertools import permutations
import pytest

from promotion.common import write
from rrsi import build, propose, lineage
import round_one as pilot
import round_idea as idea


def test_order_limits_and_scopes():
    schedule = pilot.schedule()
    assert schedule == pilot.schedule()
    assert sorted(tuple(x["arm"] for x in g) for g in schedule) == sorted(
        permutations(pilot.ARMS)
    )
    assert {(g[0]["task"], g[0]["repeat"]) for g in schedule} == {
        (t, i) for t in idea.TASKS for i in range(2)
    }
    assert pilot.N == 18 and pilot.BUDGET["tokens"] + 2 * pilot.CAP == 4_000_000
    assert all(len({(s["task"], s["repeat"]) for s in g}) == 1 for g in schedule)


def test_single_safe_patch(tmp_path):
    root = tmp_path / "src"
    path = root / propose.WINDOWS["transcript"][0]
    path.parent.mkdir(parents=True)
    path.write_text(
        'fn render_turn_prompt_with_system() { out.push_str("## Conversation\\n"); }\n/// Renders optional system instructions'
    )
    for path in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml"):
        (root / path).touch()
    for path in (".cargo", "xtask"):
        (root / path).mkdir()
    before = build.identity(root)
    anchor = idea.HEADER
    edit = dict(before=anchor, after=anchor + "Consider the evidence." + r"\n")
    spec = idea.checked_spec(root, edit)
    assert spec["root"] == before == build.identity(root) and spec["source"] != before
    assert len(spec["changes"]) == 1 and spec["changes"][0]["component"] == "transcript"
    for bad in (
        "",
        "no prefix",
        anchor + '"; panic!(' + r"\n",
        anchor + "unsafe" + r"\n",
        anchor + "hidden.cpp" + r"\n",
    ):
        with pytest.raises(ValueError):
            idea.checked_spec(root, dict(before=anchor, after=bad))


def observations():
    return [
        dict(
            **s,
            verified_delivery=s["arm"] == "child",
            functional_grade="pass",
            handoff="answered",
            tokens=100,
            calls=2,
            seconds=1.0,
            exposed=int(s["arm"] == "child"),
            compact_reviews=0,
        )
        for group in pilot.schedule()
        for s in group
    ]


def test_strong_signal_cannot_change_parent():
    rows = observations()
    report = pilot.summarize(rows)
    assert (
        report["quantitative_screen"]
        and not report["advance"]
        and not report["production"]
    )
    assert report["parent"] == "H0"
    assert report["matched"]["child_vs_copy"] == {"gain": 6}
    with pytest.raises(ValueError):
        pilot.summarize(rows[1:])


def test_no_credit_for_activation_or_harm():
    rows = observations()
    assert not pilot.summarize([dict(x, exposed=0) for x in rows])[
        "quantitative_screen"
    ]
    control = next(x for x in rows if x["arm"] == "copy")
    control["verified_delivery"] = True
    child = next(
        x
        for x in rows
        if x["arm"] == "child"
        and x["task"] == control["task"]
        and x["repeat"] == control["repeat"]
    )
    child["verified_delivery"] = False
    assert not pilot.summarize(rows)["quantitative_screen"]
    assert pilot.summarize(rows)["matched"]["child_vs_copy"]["loss"] == 1


def test_no_double_proposal_or_unpaid_replay(tmp_path):
    out = tmp_path / "proposal"
    out.mkdir()
    with pytest.raises(ValueError, match="reserved proposal"):
        (tmp_path / "controls.json").write_text("{}")
        idea.generate(tmp_path, {}, True)
    with pytest.raises(ValueError, match="missing proposal"):
        idea.generate(tmp_path, {}, False)


def test_changed_receipt_or_unsupported_profile(tmp_path):
    row = dict(arm="child", task="live_rule", repeat=1, calls=1)
    dest = tmp_path / "trials/live_rule.1.child/0"
    write(dest / "native.json", row)
    write(
        dest / "request-0.json",
        dict(prompt="first", mode="codebox", repair_state={"phase": "initial"}),
    )
    write(dest / "cli-0.json", dict(repair_profile="review"))
    with pytest.raises(ValueError, match="profile mismatch"):
        pilot.evidence(dict(cli=dict(repair_profile="review")), row, tmp_path)
    with pytest.raises(ValueError, match="unmatched"):
        pilot.evidence({}, dict(row, calls=2), tmp_path)


def test_receipts_fail_closed_on_interruption(tmp_path):
    out = tmp_path / "out"

    def fail():
        raise RuntimeError("connection error")

    with lineage.exclusive(out, {}) as journal, pytest.raises(RuntimeError):
        journal.metered("group", {}, "solver", pilot.BUDGET, dict(calls=6), fail)
    with (
        lineage.exclusive(out, {}) as journal,
        pytest.raises(ValueError, match="unsettled"),
    ):
        journal.metered("group", {}, "solver", pilot.BUDGET, dict(calls=6), fail)


def test_pending_call_is_not_a_free_answer(tmp_path):
    from round_summary import account

    write(tmp_path / "request-0.json", {})
    assert account(tmp_path, set())["unknown"] == 1
    write(tmp_path / "cli-0.json", {"error": "timeout"})
    assert account(tmp_path, set())["unknown"] == 1


def test_cost_includes_cached_once_and_rejects_duplicate_ids(tmp_path):
    from round_summary import account

    write(tmp_path / "request-0.json", {})
    write(
        tmp_path / "cli-0.json",
        dict(
            events=[
                dict(type="thread.started", thread_id="scripted"),
                dict(
                    type="turn.completed",
                    usage=dict(
                        input_tokens=140, output_tokens=9, cached_input_tokens=120
                    ),
                ),
            ]
        ),
    )
    ids = set()
    summary = account(tmp_path, ids)
    assert summary["tokens"] == 149 and summary["cached"] == 120
    with pytest.raises(ValueError, match="duplicate"):
        account(tmp_path, ids)


@pytest.mark.parametrize("refused", [True, False])
def test_pre_dispatch_refusal_and_lost_reply_are_separate(
    tmp_path, monkeypatch, refused
):
    from eval_suite import campaign, workers
    from luna import cli_study
    from rrsi import transport
    from round_summary import account

    fixture = tmp_path / "task"
    (fixture / "workspace").mkdir(parents=True)
    (fixture / "workspace/file.hpp").write_text("start")
    task = dict(
        folder=str(fixture),
        editable=["file.hpp"],
        prompt="edit",
        sha256=campaign.fingerprint(workers.files(fixture)),
    )
    out = tmp_path / "out"
    out.mkdir()

    class Host:
        count = 0

        def call(self, req, timeout, check):
            self.count += 1
            if self.count > 1:
                raise ValueError("exhausted inference budget")
            return dict(
                exit=0,
                seconds=0.1,
                answer="scripted",
                repair_state=req["repair_state"],
                events=[
                    dict(type="thread.started", thread_id="first"),
                    dict(
                        type="turn.completed",
                        usage=dict(
                            input_tokens=40, output_tokens=3, cached_input_tokens=35
                        ),
                    ),
                ],
            )

    def fake(plan, work, question, call, *args):
        call({"prompt": "first"})
        call({"prompt": "second"})
        pytest.fail("exhausted trial continued")

    monkeypatch.setattr(cli_study, "codebox", fake)
    host = Host()
    with transport.allowance(1 if refused else 2, 60):
        row = cli_study.trial(
            dict(delivery="state-aware", transport="rrsi-cli"),
            task,
            "native",
            out,
            60,
            transport.Limited(host),
        )
    assert row["status"] == "invalid" and not row["passed"]
    assert row["observed_tokens"] == 43
    bill = account(out, set())
    if refused:
        assert row["tokens"] == 43 and host.count == 1
        assert bill["unknown"] == 0 and bill["refused"] == 1
        (out / "request-1.json").write_text("{}")
        with pytest.raises(ValueError, match="inconsistent"):
            account(out, set())
    else:
        assert row["tokens"] is None and host.count == 2
        assert bill["unknown"] == 1 and bill["refused"] == 0
