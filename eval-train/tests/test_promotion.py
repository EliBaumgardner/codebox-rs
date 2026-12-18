"""Release contract, signed artifact identity and interruption tests."""

import subprocess
import time

import pytest

from promotion import authorize, common, pipeline, qualify, store


def release(tmp_path):
    base = tmp_path / "active"
    candidate = tmp_path / "candidate"
    base.write_bytes(b"old")
    candidate.write_bytes(b"new")
    a, b = map(common.digest, (base, candidate))

    def smoke(exe, *, expected_fix):
        assert exe.read_bytes() == (b"new" if expected_fix else b"old")
        return dict(ok=True)

    st = store.Store(tmp_path / "local", base, smoke)
    with st.lock():
        st.stage(candidate, a, b)
    key, public = authorize.keypair(tmp_path / "operator")
    st.copy(public, st.root / "operator.pem", common.digest(public))
    receipt = dict(
        candidate=b,
        production=a,
        reference=a,
        sequence=0,
        policy="native-empty-default-v1",
        decision="promote",
        review="approved",
        stages=["development", "validation", "qualification", "canary"],
        expires=int(time.time()) + 3600,
    )
    for field in ("plan", "source", "evidence", "patch", "controller", "tests"):
        receipt[field] = common.fingerprint(field)
    path = tmp_path / "permit"
    signature = tmp_path / "permit.sig"
    common.write(path, receipt)
    authorize.sign(path, key, signature)
    return st, path, signature, a, b


def test_promote_only_signed_pair_and_rollback(tmp_path):
    st, p, s, a, b = release(tmp_path)
    with st.lock():
        state = st.promote(p, s)
        assert (
            state["reference"] == a
            and state["previous"] == a
            and state["production"] == b
        )
        assert common.digest(st.live) == b
        assert {f.name for f in st.objects.iterdir()} == {a, b}
        with pytest.raises(ValueError):
            st.rollback(a)
        assert st.rollback(b)["production"] == a
        assert common.digest(st.live) == a
        st.stage(st.obj(b), a, b)
        with pytest.raises(ValueError):
            st.promote(p, s)


@pytest.mark.parametrize(
    "field",
    [
        "tests",
        "candidate",
        "production",
        "sequence",
        "reference",
        "decision",
        "review",
        "stages",
    ],
)
def test_modified_record_never_switches(tmp_path, field):
    st, p, s, a, b = release(tmp_path)
    record = common.read(p)
    record[field] = "forged"
    common.write(p, record, replace=True)
    with pytest.raises(subprocess.CalledProcessError):
        with st.lock():
            st.promote(p, s)
    assert common.digest(st.live) == a


@pytest.mark.parametrize(
    "key,value",
    [
        ("stages", ["development"]),
        ("review", "pending"),
        ("expires", 1),
        ("decision", "retain"),
        ("sequence", 90),
        ("source", "bad"),
    ],
)
def test_inadequate_proof_is_refused_even_before_switch(tmp_path, key, value):
    st, p, s, a, b = release(tmp_path)
    r = common.read(p)
    r[key] = value
    with pytest.raises(ValueError):
        store.verify_release(st.check(), r)


def test_fault_after_switch_automatically_restores(tmp_path):
    st, p, s, a, b = release(tmp_path)

    def fail(exe, *, expected_fix):
        if exe == st.live:
            assert common.digest(exe) == b
            raise RuntimeError("postflight error")

    st.probe = fail
    with st.lock(), pytest.raises(RuntimeError):
        st.promote(p, s)
    assert common.digest(st.live) == a and st.check()["sequence"] == 0
    assert not st.pending.exists()


def test_interrupted_activation_and_divergent_update(tmp_path):
    st, p, s, a, b = release(tmp_path)
    old = st.check()
    after = dict(old, production=b)
    common.write(st.pending, dict(before=old, after=after))
    st.live.write_bytes(b"new")
    with st.lock():
        assert st.check() == old
    assert st.live.read_bytes() == b"old"
    common.write(st.pending, dict(before=old, after=after))
    st.live.write_bytes(b"unrelated")
    with pytest.raises(ValueError):
        with st.lock():
            pass
    assert st.live.read_bytes() == b"unrelated"


def test_modified_binary_and_stale_receipt(tmp_path):
    st, p, s, a, b = release(tmp_path)
    st.obj(b).chmod(0o755)
    st.obj(b).write_bytes(b"other")
    with pytest.raises(ValueError):
        with st.lock():
            st.promote(p, s)
    assert common.digest(st.live) == a


def test_gate_requires_each_control_and_valid_counts():
    cases = [
        dict(
            id="failure",
            old=False,
            new=True,
            expected=True,
            other_checks_unchanged=True,
        ),
        dict(
            id="protected",
            old=False,
            new=False,
            expected=False,
            other_checks_unchanged=True,
        ),
    ]
    assert common.summary(cases, 1)["corrections"] == 1
    for broken in [
        cases[:1],
        cases + [cases[0]],
        [cases[0], dict(cases[1], new=True)],
        [dict(cases[0], other_checks_unchanged=False), cases[1]],
    ]:
        with pytest.raises(ValueError):
            common.summary(broken, 1)
    with pytest.raises(ValueError):
        qualify.compare({"x": True}, {}, {}, {})
    with pytest.raises(ValueError):
        common.gate_result('{"checks":[],"passed":true}')


def test_statistical_hold_not_converted_to_promotion():
    validated = dict(
        selected="candidate",
        release="retain",
        incomplete=False,
        retention_unresolved=False,
        unknown_spend=0,
    )
    row = dict(
        decision="improved",
        losses=[],
        protected_uncertain=[],
        tokens_delta=0,
        total_tokens_delta=0,
    )
    confirmed = dict(
        validated,
        selected=None,
        release="recommend_review",
        comparisons={"candidate": {"baseline/heldout": row, "milestone/heldout": row}},
    )
    pair = dict(nominate=True, signal="gain", holds=[])
    assert pipeline.campaign_clearance(confirmed, validated, pair) == "candidate"
    for bad in (
        dict(confirmed, incomplete=True),
        dict(confirmed, selected="other"),
        dict(confirmed, comparisons={}),
        dict(confirmed, release="retain"),
    ):
        with pytest.raises(ValueError):
            pipeline.campaign_clearance(bad, validated, pair)
    with pytest.raises(ValueError):
        pipeline.campaign_clearance(
            confirmed, validated, dict(pair, holds=["increased tokens"])
        )


def test_macro_isolation_never_converts_a_regression_to_a_pass():
    rows = [
        dict(id=name, expected=goal, old=old, new=new, other_checks_unchanged=True)
        for name, goal, old, new in (
            ("luau", True, False, False),
            ("macro_only", True, False, False),
            ("save_switch", True, False, True),
            ("expanded", True, False, True),
            ("explicit_expanded", True, True, True),
            ("expanded_broken", False, False, False),
        )
    ]
    assert qualify.evaluate_canary(rows)["exceptions"] == ["luau", "macro_only"]
    for idx, field in [
        (0, "old"),
        (1, "old"),
        (3, "new"),
        (5, "new"),
        (4, "other_checks_unchanged"),
    ]:
        patched = [dict(row) for row in rows]
        patched[idx][field] = not patched[idx][field]
        with pytest.raises(ValueError):
            qualify.evaluate_canary(patched)


def test_replay_uses_case_identity_after_json_roundtrip(tmp_path):
    expect = {"z": True, "a": False}
    oracle = {k: {"g++": v, "clang++": v} for k, v in expect.items()}

    def observed(passed):
        return [
            dict(
                report=dict(
                    passed=passed,
                    checks=[
                        dict(name=name, passed=passed, exit_code=int(not passed))
                        for name in (
                            "native-parse-syntax",
                            "native-design-rules",
                            "native-readability",
                        )
                    ],
                )
            )
        ] * 3

    actual = {k: observed(v) for k, v in expect.items()}
    common.write(tmp_path / "labels", expect)
    saved = common.read(tmp_path / "labels")
    before = qualify.compare(expect, oracle, actual, actual)
    assert before == qualify.compare(saved, oracle, actual, actual)
    assert qualify.evaluate(before, "development", True)["corrections"] == 0
    with pytest.raises(ValueError):
        qualify.evaluate([dict(before[0], old=True)], "development", True)


def test_campaign_preserves_binary_cost_and_validation_boundaries():
    from promotion.campaign_gate import eligible

    a, b, c = ("a" * 64, "b" * 64, "c" * 64)
    arms = {
        k: dict(binary=k, sha256=v)
        for k, v in zip(("baseline", "milestone", "change"), (a, b, c))
    }
    plan = dict(
        arms=arms,
        objective="quality",
        retries=0,
        repeats=3,
        reasoning_effort="low",
        image="sha256:" + a,
    )
    scope = dict(selection=b, patch=c, source=a)
    policy = dict(
        manifest=dict(
            incumbent=a, candidate=c, source=a, patch=c, unit_before=a, unit_after=a
        ),
        image=plan["image"],
        reference=b,
    )
    reports = {
        f"{control}/{split}": dict(
            losses=[],
            regressions=[],
            protected_uncertain=[],
            eligible=True,
            tokens_delta=0,
            total_tokens_delta=0,
        )
        for split in ("evolve", "val", "retention")
        for control in ("baseline", "milestone")
    }
    selection = dict(
        selected="change",
        run=b,
        incomplete=False,
        unknown_spend=0,
        retention_unresolved=False,
        release="retain",
        comparisons={"change": reports},
    )
    assert eligible(plan, selection, policy, scope) == "change"
    for wrong in [
        dict(scope, source=c),
        dict(scope, selection=a),
        dict(scope, patch=a),
    ]:
        with pytest.raises(ValueError):
            eligible(plan, selection, policy, wrong)
    for field, bad in [
        ("eligible", False),
        ("losses", ["task"]),
        ("tokens_delta", 1),
        ("total_tokens_delta", 1),
    ]:
        row = reports["baseline/val"]
        prior = row[field]
        row[field] = bad
        with pytest.raises(ValueError):
            eligible(plan, selection, policy, scope)
        row[field] = prior
    arms["change"]["sha256"] = b
    with pytest.raises(ValueError):
        eligible(plan, selection, policy, scope)


def test_campaign_switch_preserves_existing_syntax_contract(tmp_path):
    st, p, s, a, b = release(tmp_path)
    gate = common.read(p)
    gate.update(policy="cpp-campaign-v1")
    with pytest.raises(ValueError):
        store.verify_release(st.check(), gate)
    gate["campaign"] = dict(selection=a, confirmation=b, evidence=a)
    f = tmp_path / "campaign"
    common.write(f, gate)
    sig = tmp_path / "campaign.sig"
    authorize.sign(f, tmp_path / "operator/signing.pem", sig)
    st.probe = lambda path, expected_fix: dict(result=expected_fix)
    with st.lock():
        state = st.promote(f, sig)
        assert state["contracts"][b] is False
        assert st.rollback(b)["production"] == a


def test_compiled_campaign_end_to_end_with_scripted_trials(tmp_path, monkeypatch):
    """Exercise real controller selection, private confirmation and replay without inference."""
    from pathlib import Path
    import shutil
    from eval_suite import campaign, workers
    from promotion import campaign_gate

    root = tmp_path / "runs" / "job"
    root.mkdir(parents=True)
    job = tmp_path / "campaigns" / "demo"
    (job / "controller").mkdir(parents=True)
    (job / "private").mkdir()
    suite = Path(__file__).resolve().parents[1]
    (job / "controller/eval-train").symlink_to(suite, target_is_directory=True)

    def task(split, number=0):
        key = split + str(number)
        path = job / "data" / key
        shutil.copytree(suite / "tasks/coding/cpp_header_mismatch", path)
        meta = campaign.read(path / "task.json")
        campaign.write(path / "task.json", dict(meta, split=split, task_id=key))
        (path / "workspace" / key).touch()
        return dict(family=key, folder=str(path))

    image = "sha256:" + "e" * 64
    monkeypatch.setattr(campaign.subprocess, "check_output", lambda *a, **kw: image)
    monkeypatch.setattr(workers, "qualify", lambda *a: None)

    def scripted(plan, task, arm, dest):
        ok = arm == plan["arms"]["new"]
        return dict(status="pass" if ok else "fail", passed=ok, tokens=1 if ok else 99)

    monkeypatch.setattr(workers, "trial", scripted)
    spec = dict(
        model="test",
        revision="1",
        image=image,
        endpoint="http://127.0.0.1/v1",
        objective="quality",
        repeats=16,
        reasoning_effort="low",
        timeout=1,
        alpha=0.05,
        token_cap=100,
        max_trials=1000,
        tasks=[task(split) for split in ("evolve", "val", "retention")],
        arms={
            k: dict(binary=v)
            for k, v in [
                ("baseline", "/bin/sh"),
                ("milestone", "/bin/sh"),
                ("new", "/bin/ls"),
            ]
        },
    )
    path = job / "plan.json"
    campaign.write(path, spec)
    plan = campaign.plan_from(path)
    selection = campaign.fingerprint(plan)
    private = [task("heldout", n) for n in range(12)]
    with pytest.raises(ValueError):
        campaign_gate.feasible(dict(plan, repeats=3), private)
    with pytest.raises(ValueError):
        campaign_gate.feasible(plan, private[:1])
    campaign.write(job / "private/batch.json", dict(selection=selection, tasks=private))
    a, b = [plan["arms"][k]["sha256"] for k in ("baseline", "new")]
    campaign.write(job / "scope.json", dict(selection=selection, patch=b, source=a))
    policy = dict(
        manifest=dict(
            incumbent=a, candidate=b, source=a, patch=b, unit_before=a, unit_after=a
        ),
        image=image,
        reference=a,
        campaign="demo",
    )
    result = campaign_gate.verify(root, policy, execute=True)
    assert result["winner"] == "new" and result["selection"] == selection
    monkeypatch.setattr(workers, "trial", lambda *a: pytest.fail("unexpected spend"))
    assert campaign_gate.verify(root, policy) == result
    next((job / "private/.reports").glob("*/trials/*/0/result.json")).unlink()
    with pytest.raises(ValueError):
        campaign_gate.verify(root, policy)
