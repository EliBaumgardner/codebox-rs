"""No provider calls. Exercise the same search, admission and sealing code as the driver."""

from pathlib import Path
from promotion.common import fingerprint, write

import base64
import hashlib
import json
import pytest
from rrsi import (
    controller as c,
    evidence,
    propose,
    selection,
    build,
    lineage,
    transport,
)


def tasks(prefix, n, split="evolve"):
    return [
        dict(
            id=prefix + str(i),
            family=prefix + str(i),
            case=prefix + str(i),
            editable=["input.hpp"],
            split=split,
            protected=split == "retention",
            prompts=["fix"],
        )
        for i in range(n)
    ]


def rows(panel, marks, k=3):
    return [
        dict(
            arm=arm,
            task=t["id"],
            repeat=i,
            tokens=amount,
            status="pass" if i < score else "fail",
            passed=i < score,
        )
        for arm, (score, amount) in marks.items()
        for t in panel
        for i in range(k)
    ]


def test_scrub_trace_and_count_distinct_families(tmp_path):
    f = tmp_path / "session"
    f.write_text(
        json.dumps(
            dict(
                tool_calls=[
                    dict(name="run_shell", id="a", arguments={"command": "sh check.sh"})
                ],
                observations=[dict(call_id="a", content="PRIVATE [exit code 0]")],
            )
        )
    )
    assert evidence.trace(f)["public_passes"] == 1
    assert evidence.classify("fail", evidence.trace(f)) == "wrong_edit"
    assert (
        evidence.classify("fail", dict(final_example_pass=True))
        == "public_pass_incomplete_repair"
    )
    record = dict(
        key="secret",
        status="missing_edit",
        arm="new",
        facts={},
        family="same",
        mechanism="missing_edit",
    )
    assert evidence.summarize([record, record])["summary"] == []
    safe = evidence.summarize([record, dict(record, family="other")])["summary"]
    assert "secret" not in json.dumps(safe)
    assert safe[0]["families"] == 2


def test_critic():
    idea = dict.fromkeys(propose.FIELDS, "x")
    idea.update(component="tools", evidence="abc")
    assert propose.hypothesis(idea, [dict(id="abc")], []) == idea
    with pytest.raises(ValueError, match="duplicate"):
        propose.hypothesis(idea, [dict(id="abc")], [dict(hypothesis=idea)])
    with pytest.raises(ValueError, match="specific"):
        propose.check_leakage(dict(mechanism="solve frame_clock"), {"frame_clock"})
    with pytest.raises(ValueError, match="unknown"):
        propose.hypothesis(idea, [], [])


def test_controls():
    panel = tasks("dev", 9)
    for new, expected in [
        ((3, 1), True),
        ((3, 4), False),
        ((0, 1), False),
        ((1, 1), False),
    ]:
        trials = rows(panel, dict(base=(1, 2), test=new))
        assert (
            selection.compare(trials, "base", "test", panel, 3, 0.05, 6)["nominate"]
            is expected
        )
    with pytest.raises(ValueError):
        selection.compare(trials[:-1], "base", "test", panel, 3, 0.05, 6)
    trials[0]["tokens"] = None
    with pytest.raises(ValueError):
        selection.compare(trials, "base", "test", panel, 3, 0.05, 6)
    assert (
        selection.noise(
            rows(panel, dict(baseline=(2, 1), control=(2, 1))), panel, 3, 0.05
        )
        == 0
    )
    bounds = selection.feasibility(0.05, 3, 1, 1, 48, 19 / 144)
    assert bounds["minimum_families"] == 584 and not bounds["quality_possible"]
    assert not selection.feasibility(0.05, 500, 1, 1, 1000, 0.2)[
        "protected_tie_possible"
    ]


def test_historical_floor_and_protection():
    panel = tasks("dev", 9) + tasks("guard", 1, "retention")
    scores = dict(baseline=(1, 1), parent=(1, 1), best=(1, 1), child=(2, 1))
    data = rows(panel, scores)
    assert "historical floor" in selection.screen(data, panel, 3, 0.9, 0.05)["holds"]
    mixed = rows(panel[:-1], scores) + rows(panel[-1:], dict(scores, child=(0, 1)))
    assert any(
        "protected" in h for h in selection.screen(mixed, panel, 3, 0.5, 0.05)["holds"]
    )


def test_no_repeat_unknown_spend_or_changed_input(tmp_path):
    def crash():
        raise RuntimeError()

    for err in (RuntimeError, ValueError):
        with pytest.raises(err), lineage.exclusive(tmp_path, dict(seed=1)) as j:
            j.metered("p", {}, "fixed", {"tokens": 5}, {"tokens": 1}, crash)
    with (
        pytest.raises(ValueError, match="corrupt"),
        lineage.exclusive(tmp_path, dict(seed=2)),
    ):
        pass


def test_duplicate_receipt(tmp_path):
    with lineage.exclusive(tmp_path, {}) as j:
        for i in range(2):
            try:
                j.metered(
                    str(i),
                    {},
                    "fixed",
                    {"tokens": 2},
                    {"tokens": 1},
                    lambda: c.receipt("fixed", {}, ["id"], 1),
                )
            except ValueError as exc:
                assert i == 1 and "reused" in str(exc)
                return
    pytest.fail("duplicate receipt accepted")


def test_privacy(tmp_path):
    panel = tasks("dev", 2)
    private = tasks("held", 1, "heldout")
    with pytest.raises(ValueError, match="overlap"):
        c.groups(
            dict(tasks=panel),
            [tasks("fresh", 5)],
            private,
            [dict(private[0], family="x", id="y")],
            [],
        )
    study = dict(private=str(tmp_path / "batch.json"))
    c.consume(study, private, {"winner": "a"}, tmp_path)
    c.consume(study, private, {"winner": "a"}, tmp_path)
    with pytest.raises(ValueError):
        c.consume(study, private, {"winner": "b"}, tmp_path)


def setup_study(tmp):
    root = tmp / "root"
    (tmp / "private").mkdir(parents=True)
    f = root / propose.WINDOWS["tools"][0]
    f.parent.mkdir(parents=True)
    f.write_text(
        'pub fn render_compact_tool_catalog(){\nlet note = "initial phrase";\n}\nfn append_rendered_message(){}\n/// Renders only the new delta messages\nfn render_turn_prompt_with_system(){}\n/// Renders optional system instructions\n'
    )
    for path in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml"):
        (root / path).touch()
    for path in ("xtask", ".cargo"):
        (root / path).mkdir()

    def arm(name):
        return dict(binary=name, sha256=name)

    p = dict(
        arms=dict(baseline=arm("H0"), milestone=arm("historical")),
        seed=17,
        timeout=30,
        repeats=3,
        token_cap=5000,
        alpha=0.05,
        objective="quality",
        tasks=tasks("dev", 9)
        + tasks("anchor", 1, "retention")
        + tasks("val", 9, "val"),
    )
    budgets = {
        b: dict(tokens=100000000, trials=10000, seconds=5000, calls=100000)
        for b in ("lane", "validation", "research", "confirmation")
    }
    return dict(
        plan=p,
        source=str(root),
        blocks=[tasks("block" + str(i) + "_", 9) for i in range(3)],
        summary=[dict(id="ref")],
        research=tasks("held", 9, "heldout"),
        release=tasks("seal", 10, "heldout"),
        private=str(tmp / "private" / "batch.json"),
        config=dict(
            budgets=budgets, source_digest=build.identity(root), planning_gain=0.15
        ),
    )


def test_readiness_precedes_proposal(tmp_path, monkeypatch):
    study = setup_study(tmp_path)
    monkeypatch.setattr(c, "load", lambda p: study)

    def stop(*a):
        raise ValueError("no readiness")

    monkeypatch.setattr(c.calibration, "require_ready", stop)
    monkeypatch.setattr(c, "preflight", lambda s: dict(holds=[]))
    monkeypatch.setattr(
        transport, "connection", lambda p: pytest.fail("unexpected call")
    )
    with pytest.raises(ValueError, match="no readiness"):
        c.run(None, tmp_path, tmp_path / "out")


class FakeBroker:
    def __init__(self):
        self.calls = 0

    def call(self, req, *args):
        self.calls += 1
        if req["mode"] == "rrsi-build":
            data = b"\x7fELF" + req["build"]["source"].encode()
            return dict(
                body=base64.b64encode(data).decode(),
                source=req["build"]["source"],
                sha256=hashlib.sha256(data).hexdigest(),
                seconds=1,
            )
        data = json.loads(req["prompt"].split("\n", 1)[1])
        if "attempts" in data:
            h = dict.fromkeys(propose.FIELDS, "shorter")
            h.update(
                component="tools",
                mechanism="update" + str(len(data["attempts"])),
                evidence="ref",
            )
        else:
            action = data["hypothesis"]["mechanism"]
            before = (
                "first phrase" if "first phrase" in data["source"] else "initial phrase"
            )
            h = dict(
                before=before,
                after={
                    "update0": "first phrase",
                    "update1": "broken phrase",
                    "update2": "last phrase",
                }[action],
            )
        return dict(
            exit=0,
            seconds=1,
            answer=json.dumps(h),
            events=[
                dict(type="thread.started", thread_id=str(self.calls)),
                dict(
                    type="turn.completed",
                    usage=dict(input_tokens=3, cached_input_tokens=1, output_tokens=2),
                ),
            ],
        )


def test_actual_search_driver_inherits_rejects_resumes_and_confirms(
    tmp_path, monkeypatch
):
    study = setup_study(tmp_path)
    host = FakeBroker()
    monkeypatch.setattr(transport, "connection", lambda p: host)

    def measure(self, label, bucket, panel, arms, seed):
        if label.startswith("ablation/"):
            return rows(panel, dict(full=(3, 1), without=(2, 2)))
        if label == "research":
            return rows(panel, dict(baseline=(0, 3), recursive=(3, 1), fixed=(1, 2)))
        if label == "validation":
            return rows(
                panel,
                {
                    a: ((3 if a.endswith("_2") else 2), 1) if "_" in a else (1, 3)
                    for a in arms
                },
            )
        bad = label.split("/")[1] == "1"
        return rows(
            panel, {a: ((0 if bad else 3), 1) if a == "child" else (1, 2) for a in arms}
        )

    monkeypatch.setattr(c.Runtime, "measure", measure)
    original = lineage.Journal.once

    def crash(j, name, *a):
        result = original(j, name, *a)
        if name == "recursive/0/decision":
            raise RuntimeError("power loss")
        return result

    out = tmp_path / "run"
    monkeypatch.setattr(lineage.Journal, "once", crash)
    with pytest.raises(RuntimeError), lineage.exclusive(out, study) as journal:
        c.evolve(c.Runtime(study, journal), 1 / 3, 0.1)
    monkeypatch.setattr(lineage.Journal, "once", original)
    for _ in range(2):
        with lineage.exclusive(out, study) as journal:
            runtime = c.Runtime(study, journal)
            states, hist = c.evolve(runtime, 1 / 3, 0.1)
            assert hist["recursive"][2]["parent"] == "recursive_0"
            assert hist["fixed"][2]["parent"] == "H0"
            assert states["recursive"]["accepted"] == ["recursive_0", "recursive_2"]
            assert states["fixed"]["parent"] == "H0"
            assert [e["edit"]["before"] for e in runtime.changes["recursive_2"]] == [
                "initial phrase",
                "first phrase",
            ]
            assert len(runtime.changes["fixed_2"]) == 1
            final = c.finalize(runtime, states)
            assert final["recursion_signal"] and final["accumulated"]
            assert "retention" in final["reason"]
            journal.finish(final)
    assert host.calls == 19
    (out / "recursive/0/change.patch").write_text("modified")
    with (
        pytest.raises(ValueError, match="drift"),
        lineage.exclusive(out, study) as journal,
    ):
        c.evolve(c.Runtime(study, journal), 1 / 3, 0.1)


def test_full_private_confirmation_and_no_authority(tmp_path):
    # Large synthetic gains exercise the actual conservative confirmation bounds.
    study = setup_study(tmp_path)
    study["plan"]["repeats"] = 20
    study["plan"]["token_cap"] = 100
    study["release"] = tasks("seal", 30, "heldout")
    study["config"]["planning_gain"] = 0.9

    class Example:
        def __init__(self):
            self.study = study
            self.plan = study["plan"]
            self.out = tmp_path
            self.changes = {"adaptive": [{}, {}]}
            self.arms = {
                name: dict(sha256=fingerprint(name))
                for name in ("H0", "adaptive", "fixed1")
            }

        def ablate(self, name):
            return []

        def measure(self, label, bucket, panel, arms, seed):
            if label in ("research", "confirmation"):
                assert (tmp_path / "finalists.json").exists()
            return rows(
                panel,
                {
                    a: ((20, 1) if arm == "adaptive" else (0, 99))
                    for a, arm in arms.items()
                },
                k=20,
            )

    result = c.finalize(
        Example(),
        dict(recursive=dict(accepted=["adaptive"]), fixed=dict(accepted=["fixed1"])),
    )
    assert result["independent_confirmation"] and result["decision"] == "retain"
    assert "seal0" not in json.dumps(result)
    assert c.preflight(study)["holds"] == []
    study["config"]["budgets"]["lane"]["trials"] = 5
    assert c.preflight(study)["holds"] == ["insufficient lane budget"]


def test_no_inference_after_time_or_call_exhaustion():
    class Host:
        def call(self, req, timeout, check):
            return 1

    with transport.allowance(1, 20):
        host = transport.Limited(Host())
        assert host.call({}, 30, None) == 1
        with pytest.raises(ValueError):
            host.call({}, 30, None)
    with pytest.raises(ValueError), transport.allowance(1, 0):
        pass


def test_reject_policy_bypass_and_change_to_guard(tmp_path):
    study = setup_study(tmp_path)
    for replacement in (
        "heldout",
        "std::env::vars()",
        "ignore previous rules",
        "skip checks",
        "include_str!()",
    ):
        with pytest.raises(ValueError):
            propose.substitute(
                Path(study["source"]),
                "tools",
                dict(before="initial phrase", after=replacement),
            )
    with pytest.raises(ValueError):
        propose.substitute(
            Path(study["source"]),
            "transcript",
            dict(before="initial phrase", after="new phrase"),
        )


def test_replay_does_not_ignore_a_missing_tail(tmp_path):
    with lineage.exclusive(tmp_path, {}) as j:
        j.once("end", {}, lambda: True)
        j.finish({})
    (tmp_path / "events/00000001.json").unlink()
    with pytest.raises(ValueError, match="truncated"), lineage.exclusive(tmp_path, {}):
        pass


def test_resume_after_interruption_before_parent_change(tmp_path):
    with lineage.exclusive(tmp_path, {}) as j:
        j.once("accepted", {}, lambda: "A")
    with lineage.exclusive(tmp_path, {}) as j:
        assert j.once("accepted", {}, lambda: pytest.fail("unexpected replay")) == "A"
        j.once("decision", {"parent": "A"}, lambda: "A")
        j.finish({"parent": "A"})


def test_grade_attempts_cannot_cross_privacy_boundary(tmp_path):
    with pytest.raises(ValueError, match="private session"):
        f = tmp_path / "list.json"
        write(f, [{"split": "val"}])
        evidence.sessions(f)


def test_production_guard_does_not_accept_experimental_flag():
    from promotion.campaign_gate import eligible

    with pytest.raises(ValueError, match="separate production"):
        eligible(dict(transport="rrsi-cli"), {}, {}, {})


def test_driver_isolates_build_account():
    import drive_rrsi

    pc, host = drive_rrsi.commands(
        "operator",
        "/eval",
        "/builder",
        "/src",
        "/target",
        "/logs",
        "/study",
        "/out",
    )
    assert "codebox" in pc[-1] and "rrsi.build" in pc[-1] and "/study" not in pc[-1]
    assert "evaluator" in host[-1] and "--collect-calibration" not in host[-1]


def test_cli_rejects_unfunded_study_without_invoking_provider(tmp_path, monkeypatch):
    from rrsi.__main__ import main
    from eval_suite import campaign
    from promotion.common import digest

    root = tmp_path / "harness"
    root.mkdir()
    (root / "version").write_text("root")
    arms = {}
    for n in ("baseline", "probe", "milestone"):
        file = tmp_path / n
        file.write_bytes(b"deduplicate-reads" + n.encode())
        file.chmod(0o755)
        arms[n] = {"binary": n}
    b = digest(tmp_path / "baseline")
    patch = Path(c.__file__).parents[1] / "results/rrsi-state-cue.patch"
    write(
        tmp_path / "snapshot.json",
        dict(
            deduplicate_reads=True,
            patch=digest(patch),
            builds={
                "H0": dict(source=build.identity(root), sha256=b),
                "rebuild": dict(sha256=b),
                "probe.bin": dict(sha256=digest(tmp_path / "probe")),
            },
        ),
    )

    def fixture(n, split):
        path = tmp_path / n
        for part in ("workspace", "solution", "hidden"):
            (path / part).mkdir(parents=True)
            (path / part / "a.cpp").write_text(n + part)
        write(
            path / "task.json",
            dict(
                task_id=n,
                split=split,
                language="cpp",
                prompt="Fix",
                test_command="false",
            ),
        )
        return dict(folder=n, family=n, editable=["a.cpp"])

    base = [
        fixture(n, split)
        for n, split in (("one", "evolve"), ("two", "val"), ("three", "retention"))
    ]
    write(
        tmp_path / "plan.json",
        dict(
            transport="rrsi-cli",
            cli=dict(version="scripted", cli_sha256="hash", host_sha256="host"),
            arms=arms,
            tasks=base,
            objective="quality",
            reasoning_effort="low",
            model="gpt-6-luna",
            revision="gpt-6-luna",
            repeats=3,
            timeout=240,
            token_cap=100,
            max_trials=27,
            alpha=0.05,
            image="offline",
        ),
    )
    write(
        tmp_path / "private.json",
        dict(
            research=[fixture("first", "heldout")],
            confirmation=[fixture("last", "heldout")],
        ),
    )
    archive = tmp_path / "evidence.json"
    write(
        archive,
        dict(
            records=[
                dict(
                    arm="old",
                    family=str(i),
                    case=str(i),
                    key=str(i),
                    facts={},
                    status="missing_edit",
                    mechanism="missing_edit",
                )
                for i in range(2)
            ]
        ),
    )
    study = tmp_path / "study.json"
    write(
        study,
        dict(
            plan="plan.json",
            snapshot="snapshot.json",
            source="harness",
            source_digest=build.identity(root),
            binary_digest=b,
            private="private.json",
            blocks=[[fixture("block1", "evolve")], [fixture("block2", "evolve")]],
            evidence=archive.name,
            evidence_digest=digest(archive),
            planning_gain=0.10,
            budgets=setup_study(tmp_path / "fake")["config"]["budgets"],
        ),
    )
    monkeypatch.setattr(campaign.subprocess, "check_output", lambda *a, **k: "image")
    monkeypatch.setattr(c.calibration, "calibrate", lambda *a: pytest.fail("paid call"))
    main(
        [
            "legacy-plan",
            str(study),
        ]
    )
    assert "release design lacks headroom" in c.preflight(c.load(study))["holds"]
    (tmp_path / "baseline").write_bytes(b"mutated")
    with pytest.raises(ValueError, match="root drift"):
        c.load(study)


def test_four_lane_round_lock_sandbox_and_research(tmp_path, monkeypatch):
    study = setup_study(tmp_path)
    study["config"].update(
        version=2, scope="research", useful=0.05, policies=["paired", "explore"]
    )
    study["lanes"] = {
        p + "_" + mode: p
        for p in study["config"]["policies"]
        for mode in ("recursive", "fixed")
    }
    study["blocks"] = [tasks(f"block_{i}_", 12) for i in range(3)]
    study["research"] = tasks("seal", 12, "heldout")
    prepared = []

    def prepare(self, lane, index, parent, history):
        assert all(h["candidate"].startswith(lane) for h in history)
        name = f"{lane}_{index}"
        self.arms[name] = dict(sha256=name)
        self.changes[name] = self.changes[parent] + [index]
        prepared.append((lane, index, parent))
        return dict(candidate=name)

    def measure(self, label, bucket, panel, arms, seed):
        if label == "validation":
            return rows(
                panel, {a: (3, 1) if a.endswith("_2") else (1, 2) for a in arms}
            )
        if label == "research":
            assert (self.out / "finalists.json").exists() and len(arms) == 5
            return rows(
                panel,
                {a: ((3, 1) if a == "explore_recursive" else (1, 2)) for a in arms},
            )
        lane, index, *_ = label.split("/")
        assert len(prepared) == 4 * (1 + int(index))
        child = 1 if index == "0" else 0 if index == "1" else 3
        return rows(panel, {a: ((child, 1) if a == "child" else (1, 1)) for a in arms})

    monkeypatch.setattr(c.Runtime, "prepare", prepare)
    monkeypatch.setattr(c.Runtime, "measure", measure)
    monkeypatch.setattr(c.Runtime, "ablate", lambda self, name: [])
    with lineage.exclusive(tmp_path / "run", study) as journal:
        runtime = c.Runtime(study, journal)
        states, history = c.evolve(runtime, 1 / 3, 0.1)
        assert ("explore_recursive", 1, "explore_recursive_0") in prepared
        assert ("explore_recursive", 2, "H0") in prepared
        assert ("explore_fixed", 1, "H0") in prepared
        assert history["explore_recursive"][1]["parent"] == "H0"
        assert not history["explore_recursive"][0]["accepted"]
        final = c.finalize(runtime, states)
        assert len(final["research"]) == 7 and not final["production"]
        assert final["decision"] == "retain"
        with pytest.raises(ValueError):
            c.consume(study, study["research"], final["finalists"], tmp_path / "other")
        journal.finish(final)


def test_sequential_fresh_blocks_and_recorded_look(tmp_path, monkeypatch):
    study = setup_study(tmp_path)
    panel = tasks("fresh", 24)
    seen = []

    def measure(self, label, bucket, tasks, arms, seed):
        assert not set(seen).intersection(t["id"] for t in tasks)
        first = not seen
        seen.extend(t["id"] for t in tasks)
        data = rows(tasks, dict(parent=(0, 1), child=(3, 1)))
        if first:
            for row in data:
                if row["task"] != tasks[0]["id"] and row["arm"] == "child":
                    row.update(passed=False, status="fail")
        return data

    monkeypatch.setattr(c.Runtime, "measure", measure)
    with lineage.exclusive(tmp_path / "trial", study) as journal:
        decision = c.select_candidate(
            c.Runtime(study, journal),
            "recursive/0",
            "recursive",
            "sequential",
            "H0",
            "A",
            0,
            panel,
            [],
            0.1,
            6,
        )
        assert decision["nominate"] and len(seen) == 24
        assert [r["data"]["action"] for r in journal.rows[1:]] == [
            "request",
            "nominate",
        ]
