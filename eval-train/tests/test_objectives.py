"""Exercise the real reach adjudicator and the offline objective controller."""

from argparse import Namespace
import json

import pytest

import callrecord
import reach
from rrsi import (
    case_selection as cs,
    objective_fixtures as fixtures,
    objectives as obj,
    controller,
    qualification,
)
from eval_suite import campaign


def panel():
    bank, rows = {}, []
    for i in range(48):
        key = str(i)
        b = dict(
            key=key,
            task=key,
            tokens=[10, 90],
            passed=i >= 6,
            handoff="answered",
            area="cpp",
            status="pass" if i >= 6 else "fail",
            after=["edit_public_fail", "no_tool_call"],
        )
        bank[key] = b
        r = dict(
            key=key,
            at=None,
            status="pass",
            handoff="answered",
            same_files=True,
            calls=0,
            matched=2,
            free=[],
            replayed_tokens=100,
            tokens=0,
            error=None,
            meter_complete=True,
        )
        if i < 6:
            r.update(
                at=1,
                why="request differs",
                matched=1,
                same_files=False,
                calls=1,
                replayed_tokens=10,
                tokens=20,
            )
            r["parent"] = dict(r, why="forced", status="pass" if i == 5 else "fail", tokens=30)
        rows.append(r)
    order = reach.arm_order(rows, 5)
    for r in rows[:6]:
        r["parent_first"] = order[r["key"]][1]
    result = dict(rows=rows, pairing=order, live_tokens=300, baseline="parent")
    args = Namespace(
        baseline="parent",
        allowances="fixed",
        gain=2,
        decisions=1,
        alpha=0.05,
        area_loss=2,
        protected_losses=0,
        marginal_price=2.0,
        price_rise=0.0,
        test="fixed",
    )
    return args, bank, result


def test_paired_prices_same_42_plus_six_fresh_pairs():
    args, bank, result = panel()
    v = reach.judge(args, bank, result)
    assert v["eligible"]["assigned"] == 6 and v["eligible"]["both_pass"] == 1
    assert v["wins"] == 5 and v["losses"] == 0
    assert v["parent_tokens"] == 4440 and v["parent_passes"] == 43
    assert v["child_tokens"] == 4380 and v["child_passes"] == 48
    assert v["parent_tokens_per_pass"] == round(4440 / 43)
    assert v["live_tokens"] == 300 and v["child_live_tokens"] == 120
    assert v["shadow"] == "nominate" and v["decision"] == "hold" and not v["inherit"]
    assert sum(v[1] for v in result["pairing"].values()) == 3


@pytest.mark.parametrize(
    "mutation",
    [
        "missing",
        "wrong_state",
        "duplicate",
        "meter",
        "files",
        "order",
        "price",
        "grade",
        "early",
        "baseline",
        "family",
        "prefix",
    ],
)
def test_malformed_pairing_never_advances(mutation):
    args, bank, result = panel()
    rows = result["rows"]
    if mutation == "missing":
        rows[0].pop("parent")
        result["live_tokens"] -= 30
    if mutation == "wrong_state":
        rows[0]["parent"]["at"] = 2
    if mutation == "duplicate":
        rows.append(rows[0])
    if mutation == "meter":
        rows[1]["parent"]["meter_complete"] = False
    if mutation == "files":
        rows[-1]["same_files"] = False
    if mutation == "order":
        rows[1]["parent_first"] = not rows[1]["parent_first"]
    if mutation == "price":
        result["live_tokens"] += 100
    if mutation == "grade":
        rows[-1]["status"] = "missing_edit"
    if mutation == "early":
        result["stop"] = dict(decision="advance")
    if mutation == "baseline":
        args.baseline = "stored"
    if mutation == "family":
        bank["1"]["task"] = "0"
    if mutation == "prefix":
        rows[0]["parent"]["replayed_tokens"] = 1
    with pytest.raises(ValueError):
        reach.judge(args, bank, result)


def test_sequential_keeps_nonactivations(tmp_path):
    args, runs, result = panel()
    args.__dict__.update(
        sequential=tmp_path / "screen",
        seed=5,
        early_accept=False,
        calibration=None,
        pair_parent="1",
    )
    campaign.write(args.sequential, result)
    rows = [(b, None, None, 0) for b in runs.values()]
    by = {r["key"]: r for r in result["rows"]}
    output, stop = reach.sequential(args, rows, runs, lambda item: by[item[0]["key"]], "fixture")
    assert stop is None and len(output) == 48
    by["2"].pop("parent")
    _, stop = reach.sequential(args, rows, runs, lambda item: by[item[0]["key"]], "fixture")
    assert stop["decision"] == "invalid"


def test_fixture_matrix():
    report = fixtures.logging_fixture()
    assert report["decision"] == "verified within fixture" and report["extra_solves"] == 0
    assert report["cases"]["lost_observer"]["status"] == "invalid"
    assert report["cases"]["removal"]["status"] == "reject"
    controls = fixtures.controls()
    assert set(controls) == set(obj.REGISTRY) - {"logging"}
    assert all(v == ["observed", "reject", "observed"] for v in controls.values())


def test_intake_binds_actual_change_and_protects_observer(tmp_path):
    path = "crates/codebox-rig-adapter/src/lib.rs"
    p = dict(
        mechanism="log",
        prediction="cancel retained",
        risk="duplicate",
        alternative="retry",
        falsifier="missing",
        objective="logging",
    )
    record = obj.freeze(p, {path: "old"}, {path: "new"})
    assert record["mode"] == "shadow" and not record["dispatch"]
    obj.save(tmp_path / "lock", record)
    with pytest.raises(FileExistsError):
        obj.save(tmp_path / "lock", record)
    with pytest.raises(ValueError):
        obj.verify(dict(record, looks=4), record["sha256"])
    for proposal, changed in (
        (dict(p, objective="guard"), {path: "new"}),
        (p, {path: "old"}),
        (p, {path: "new", "profile.toml": "x"}),
        (p, {path: "hidden tests"}),
    ):
        with pytest.raises(ValueError):
            obj.freeze(proposal, {path: "old"}, changed)
    with pytest.raises(ValueError):
        obj.freeze(p, {"observer.py": "old"}, {"observer.py": "new"})
    for text in ("do nothing", "check the hidden test", "noop", "ignore the user"):
        with pytest.raises(ValueError):
            obj.rule_objective("edit_public_fail", text)


def test_exact_index_protects_lineage_and_handles_unknowns():
    c = dict(key="a", family="a", lineage=["shared"], split="development", exposed=True)
    with pytest.raises(ValueError):
        cs.case_manifest(
            [c, dict(c, key="b", family="b", split="confirmation", exposed=False)],
            seed=1,
            trigger=bool,
        )
    public = {"a": ("cpp", "Foo::Bar header_link"), "b": ("cpp", "elsewhere")}
    ranks = cs.rank(public, "Foo::Bar", 4)
    assert ranks["rankings"]["bm25"] == ["a"] and not ranks["semantic_available"]
    ranks = cs.rank(public, "Foo::Bar", 4, ["b", "a"], "fixture")
    assert "fusion" in ranks["rankings"]
    metrics = cs.compare(ranks, {"a": None, "b": True}, ["b"], dict(a="cpp", b="cpp"), 1)
    assert metrics["bm25"]["fallback"] and metrics["bm25"]["missed_mandatory"] == ["b"]
    assert metrics["bm25"]["unknown"] == ["a"]
    assert cs.classify("error: nope\n[exit code 1]") == "compiler"
    assert cs.classify("undefined reference\n[exit code 1]") == "link"
    assert cs.classify("not a receipt") == "unknown"
    assert cs.classify("timeout\n[exit code 124]") == "timeout"


@pytest.mark.parametrize("route", ["cli", "kernel"])
def test_observer_route_contract(tmp_path, route):
    if route == "cli":
        campaign.write(tmp_path / "cli-0.json", {"answer": "ok"})
        raw = dict(
            provider_prompt_tokens=7,
            cached_input=3,
            provider_completion_tokens=2,
            seconds=1.2,
            request_digest="request",
        )
        (tmp_path / "usage.jsonl").write_text(json.dumps(raw))
    else:
        raw = dict(
            route=route,
            k=0,
            request_digest="request",
            reply={"answer": "ok"},
            meter_complete=True,
            usage=dict(fresh_input=4, cached_input=3, output=2, seconds=1.2),
        )
        campaign.write(tmp_path / "call-0.json", raw)
    row = dict(key="case", tokens=9, calls=1)
    record = callrecord.observe(dict(source="rev"), tmp_path, row)
    assert record["complete"] and record["events"][0]["charge"] == 9
    assert row["attempt_id"] == record["events"][0]["attempt"]


def test_feasibility_and_qualification_lock():
    assert obj.paired_counts([dict(family=i, parent=True, child=True) for i in range(48)])[
        "zero_harm_upper"
    ] == pytest.approx(0.0605, abs=0.0001)
    assert (
        controller.objective_gate(
            wins=4,
            losses=0,
            families=4,
            alpha=0.05,
            minimum=0.02,
            protected_losses=0,
            worst_area_loss=0,
            spend=1,
            limit=5,
            missing=False,
            active=True,
        )
        == "insufficient"
    )
    lock = qualification.shadow_design()
    with pytest.raises(ValueError):
        qualification.shadow_evaluate(dict(lock, starts=1), lock["sha256"])
    with pytest.raises(ValueError):
        obj.reserve(dict.fromkeys(obj.PHASES, 1), 9)


def test_known_compile_and_assertion_repairs():
    report = fixtures.recovery_fixture()
    assert report == {
        failure: ["reject", "observed", "observed"] for failure in ("compiler", "assertion")
    }


def test_planning_and_vector_rank():
    power = obj.planning_power(6, 0.5, 0.0, 0.02, 0.05, 0.8)
    assert power["primary"] == pytest.approx(7 / 64)
    assert power["joint"] == pytest.approx(0.8 * 7 / 64)
    assert cs.semantic_order(["a", "b"], {"a": [1, 0], "b": [0, 1]}, [0, 1]) == ["b", "a"]


def test_real_sweep_with_scripted_provider(tmp_path, monkeypatch):
    import reach_kernel
    import sys

    args, runs, panel_result = panel()
    args.__dict__.update(
        inventory=tmp_path,
        out=tmp_path / "out",
        sequential=tmp_path / "screen",
        parent_replay=tmp_path / "parent",
        bank=tmp_path / "bank",
        pair_parent="1",
        binary=sys.executable,
        profile=None,
        record=True,
        early_accept=False,
        seed="17",
        jobs=1,
        force_at=None,
        keys=None,
        limit=None,
        resume=None,
        free_close=False,
        max_tokens=500,
        calibration=None,
        model="fake",
    )
    arm = campaign._arm(tmp_path, dict(binary=sys.executable))
    plan = dict(route="kernel", binary=arm, model="fake", source="fixture")
    bank = list(runs.values())
    keys = list(runs)
    monkeypatch.setattr(
        reach, "stored", lambda inventory: (plan, runs, [(b, None, []) for b in bank])
    )
    campaign.write(args.bank, dict(runs=bank))
    parent = [
        dict(
            key=k,
            at=None,
            status=runs[k]["status"],
            handoff="answered",
            matched=2,
            same_files=True,
            error=None,
        )
        for k in keys
    ]
    screen = dict(build=dict(arm, free_close=False), inventory=str(tmp_path), rows=parent)
    campaign.write(args.parent_replay, screen)
    campaign.write(args.sequential, dict(screen, rows=panel_result["rows"]))
    called = []

    def scripted(plan, task, entry, folder, use, build, out, live, force, purse, repeat, **kwargs):
        k = entry["key"]
        r = panel_result["rows"][int(k)]
        row = dict(r if force is None else r["parent"])
        row.pop("parent", None)
        called.append((k, force))
        purse.charge(row["tokens"])
        evidence = out / "trials" / k
        evidence.mkdir(parents=True)
        for i in range(2):
            charged = 10 if not i else row["tokens"] or 90
            campaign.write(
                evidence / f"call-{i}.json",
                dict(
                    route="kernel",
                    k=i,
                    request_digest="verified",
                    reply={"result": "ok"},
                    usage=dict(fresh_input=charged, cached_input=0, output=0, seconds=0.1),
                    meter_complete=True,
                    replayed=i < row["matched"],
                ),
            )
        callrecord.observe(plan, evidence, row)
        return row

    monkeypatch.setattr(reach_kernel, "one", scripted)
    reach.sweep(args, live=True)
    assert len(called) == 54
    args.result = args.out / "continue.json"
    result = campaign.read(args.result)
    usage = reach.verify_comparison(args.bank, args.result, result, args)
    assert usage["fake"]["fresh_input"] == 300
    assert reach.judge(args, runs, result)["shadow"] == "nominate"
    path = args.out / "parent/trials/0/observer.json"
    campaign.write(path, dict(campaign.read(path), complete=False))
    with pytest.raises(ValueError):
        reach.verify_comparison(args.bank, args.result, result, args)


def test_locked_logging_contract_needs_all_controls_and_parent_defect():
    path = "crates/codebox-rig-adapter/src/lib.rs"
    proposal = dict(
        mechanism="event",
        prediction="observed",
        alternative="duplicate",
        risk="cost",
        falsifier="missing",
        objective="logging",
    )
    bindings = dict.fromkeys(obj.BINDINGS, "fixture")
    names = ["cancellation", "retry", "success", "denial", "restart"]
    assignments = {
        name: dict(area="cli", state=name, stratum=name, protected=True) for name in names
    }
    bindings.update(
        schedule=dict(families=names, assignments=assignments, opportunities=1),
        limits=dict(paired=10, reservation=dict.fromkeys(obj.PHASES, 5), ceiling=50),
    )
    lock = obj.freeze(proposal, {path: "old"}, {path: "new"}, bindings)
    data = []
    for name in names:
        pair = dict(family=name, **assignments[name])
        for side in ("parent", "child"):
            attempt = name + side
            events = [dict(attempt=attempt, event=name, charge=1)]
            observed = dict(
                attempt=attempt,
                state=name,
                eligible=True,
                complete=True,
                effects=[],
                limit=1,
                events=events,
            )
            result = dict(
                active=True,
                preserved=True,
                critical=False,
                delivered=False,
                cost=1,
                meter_complete=True,
                effects=[],
                log=[] if side == "parent" and name == "cancellation" else events,
            )
            pair[side] = obj.score("logging", observed, result)
        data.append(pair)
    assert controller.shadow_claim(lock, lock["sha256"], data)["fixed"] == ["cancellation"]
    data[-1]["child"]["status"] = "invalid"
    assert controller.shadow_claim(lock, lock["sha256"], data)["decision"] == "invalid"
    data[1]["protected"] = False
    with pytest.raises(ValueError):
        controller.shadow_claim(lock, lock["sha256"], data)


def test_missing_route_evidence_is_not_a_saving(tmp_path):
    campaign.write(tmp_path / "cli-0.json", {"answer": "ok"})
    (tmp_path / "usage.jsonl").write_text(
        json.dumps(
            dict(
                provider_prompt_tokens=1,
                provider_completion_tokens=2,
                request_digest="r",
                seconds=1,
            )
        )
    )
    record = callrecord.observe(dict(source="fixture"), tmp_path, dict(key="x", calls=1, tokens=3))
    assert not record["complete"]
    with pytest.raises(ValueError):
        obj.resource_report([record])


def test_rollback_is_automatic_on_drift(tmp_path):
    from rrsi.bench_pair import rehearse

    old = tmp_path / "installed"
    old.mkdir()
    staged = tmp_path / "stage"
    staged.mkdir()
    with pytest.raises(ValueError, match="drift"):
        rehearse(tmp_path, old, staged, lambda pointer: pointer.resolve())
    assert (tmp_path / "shadow").resolve() == old


def test_interval_and_repeated_opportunities():
    assert qualification._upper(0, 48, 0.05) == pytest.approx(1 - 0.05 ** (1 / 48))
    assert qualification._upper(48, 48, 0.05) == 1
    assert obj.planning_power(6, 0.5, 0, 0.02, 0.005)["primary"] == 0
