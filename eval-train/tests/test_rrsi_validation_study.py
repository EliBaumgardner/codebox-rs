from dataclasses import replace
from statistics import mean

import pytest

from rrsi import branches as b, validation_study as study
from rrsi.validation_policy import (
    Review,
    evaluate,
    final_audit,
    losses,
    OPTIONS,
    CHALLENGERS,
)
from rrsi.validation_receipts import (
    Receipt,
    Pool,
    Score,
    World,
    AREAS,
    GENERATORS,
    CORE,
    STRESS,
    effects,
)


@pytest.fixture
def pool():
    p = Receipt("pass", 50000, 3, 25)
    f = Receipt("fail", 54000, 3, 30)
    m = Receipt("missing_edit", 15000, 1, 5)
    return Pool({a: [(p,) * 6, (f, m, p, p, f, p)] for a in AREAS})


def score(counts, anchor=3, tokens=100):
    n = len(counts)
    mask = bytes(i < x for x in counts for i in range(3))
    return Score(
        tuple(counts),
        anchor,
        tokens * n,
        3 * n - sum(counts),
        0,
        1,
        False,
        mask,
        (tokens,) * n,
        n,
    )


@pytest.mark.parametrize(
    "field,value",
    [
        ("status", "invalid"),
        ("tokens", None),
        ("tokens", 200001),
        ("calls", 0),
        ("seconds", 241),
        ("seconds", float("nan")),
    ],
)
def test_reject_bad_inputs(field, value):
    with pytest.raises(ValueError):
        replace(Receipt("pass", 2, 1, 3), **{field: value})


def test_matched_flips_survive_cancellation():
    old = score([1, 1])
    new = replace(old, passes=bytes([0, 1, 0, 1, 0, 0]))
    assert not any(b.delta(old, new))
    assert losses(old, new) == [0]


def test_replicate_whole_block(pool):
    world = World(pool, "five", 491, "triples")
    assert world.families(5, 24) is world.families(7, 24)
    assert world.families(5, 24) is not world.families(6, 24)
    assert world.score(5, b.ROOT, 24) != world.score(7, b.ROOT, 24)
    with pytest.raises(ValueError):
        world.measure("confirmation", 3, (b.ROOT, "c0_0"))
    world.freeze("c0_0")
    with pytest.raises(ValueError):
        world.freeze("c0_1")


def test_localized_and_cumulative_effects(pool):
    for case in ("localized", "localized_saved", "cascade"):
        a = effects(case, 1, 2)
        z = effects(case, 2, 2)
        assert mean(a) == pytest.approx(0.05)
        assert mean(z) == pytest.approx(0.05)
        assert z[2] == (-0.1 if case == "cascade" else -0.2)
    w = World(pool, "cascade", 71, "draws")
    a = w.propose(0, (b.ROOT,) * 4, [])
    z = w.propose(1, (a[0].name, b.ROOT, b.ROOT, b.ROOT), a)
    assert min(w.latent(z[0].name, True)) < min(w.latent(z[1].name, True))


@pytest.mark.parametrize(
    "policy,passes",
    [
        ("fresh", True),
        ("repeat", True),
        ("fresh-strict", False),
        ("repeat-strict", False),
        ("fresh-positive-late", False),
    ],
)
def test_independent_review(policy, passes):
    archive = [
        b.Attempt(f"c{i}_{j}", b.ROOT, str(j)) for i in range(2) for j in range(2)
    ]

    def measure(stage, _, items):
        assert [x.name for x in items] == (
            ["c0_0", "c1_0"] if stage == "validation" else ["c0_0"]
        )
        child = score(([0] + [2] * 23) if stage == "validation" else [1] * 24)
        return {b.ROOT: score([1] * 24), **{x.name: child for x in items}}

    assert (Review(policy).select(archive, measure) != b.ROOT) == passes


@pytest.mark.parametrize("policy", CHALLENGERS)
def test_recurrence_and_protected_gates(policy):
    a = b.Attempt("c0_0", b.ROOT, "x")
    for late in (score([0] * 4 + [2] * 20), score([3] * 24, anchor=2)):

        def measure(stage, _, items):
            return {
                b.ROOT: score([1] * 24),
                a.name: score([0] * 4 + [2] * 20) if stage == "validation" else late,
            }

        assert Review(policy).select([a], measure) == b.ROOT


def test_alarm_targets_hidden_harm_and_does_not_certify_tie():
    base = score([1] * 300, 0)
    new = score([0] * 50 + [2] * 250, 0)
    assert sum(b.delta(base, new)) > 0
    a = final_audit(base, new)
    assert a["alarm_api"] == 1 and not a["alarm_ui"]
    assert not final_audit(base, base)["retention_supported"]


def test_reprice_and_charge_extra_calls(pool):
    chance, donors, scale = pool.profile("api", 0.05, 0)
    assert chance == pytest.approx(0.2)
    assert (
        pool.means["api"] + 0.05 * (50000 - (54000 * 2 + 15000) / 3)
    ) * scale == pytest.approx(pool.means["api"])
    assert all(x.status == "pass" for x in donors)
    w = World(pool, "raw", 121, "draws")
    s = w.draw(8, "H0", 300, (0.2,) * 6)
    assert s.recovered > 0 and s.extra_calls == 2 * s.recovered
    assert s.extra_tokens == 35000 * s.recovered


@pytest.mark.parametrize("gen", GENERATORS)
def test_reproducible_full_search(pool, gen):
    for case in CORE + STRESS:
        args = (pool, gen + "/" + case, 400, 2, OPTIONS)
        label, r, root = study.batch(args)
        assert root["slots"] == 144
        assert study.batch(args) == (label, r, root)
        assert all(x["max_slots"] <= 3015 for x in r.values())
        if case == "invalid":
            assert all(x["unsettled"] == 2 and not x["nominated"] for x in r.values())
        if case == "protected":
            assert all(not x["confirmed"] for x in r.values())


def test_strict_reuses_unmodified_path(pool):
    w = World(pool, "five", 111, "triples")
    tol = w.calibrate()
    reference = b.tournament(w, study.PRIMARY, tol)
    audit = evaluate(w, study.PRIMARY, "strict", tol)
    assert audit["nominated"] == reference["nomination"]
    assert audit["tokens"] == reference["tokens"]
    assert audit["slots"] == reference["slots"]


def test_schedules_do_not_overlap():
    ranges = sorted(
        (s, s + n) for phase in study.PHASES for s, n in study.schedule(phase).values()
    )
    assert all(a[1] <= z[0] for a, z in zip(ranges, ranges[1:]))


def test_selection_prefers_risk_then_sensitivity():
    summaries = {p: dict(risk_upper=0.051, power_lower=0.99) for p in CHALLENGERS}
    summaries["fresh"] = dict(risk_upper=0.04, power_lower=0.32)
    summaries["repeat"] = dict(risk_upper=0.04, power_lower=0.39)
    assert study.choose(summaries) == "repeat"


def test_freeze_binding_and_tamper_detection(tmp_path, monkeypatch, pool):
    out = tmp_path / "out"
    monkeypatch.setattr(study, "load", lambda *a: (pool, {}))
    monkeypatch.setattr(study, "N", 1)
    monkeypatch.setattr(study, "STRESS_N", 1)

    class Serial:
        def __init__(self, **kw):
            pass

        def __enter__(self):
            return self

        def __exit__(self, *a):
            pass

        def map(self, f, jobs):
            return map(f, jobs)

    monkeypatch.setattr(study, "ProcessPoolExecutor", Serial)

    def run(p):
        return study.run(p, None, None, out)

    run("freeze")
    with pytest.raises(FileExistsError):
        run("freeze")
    with pytest.raises(FileNotFoundError):
        run("replicate")
    chosen = run("compare")["selected"]
    with pytest.raises(ValueError):
        run("compare")
    assert run("replicate")["selected"] == chosen
    assert not run("verify")["live_search"]
    path = out / "compare.json"
    path.write_bytes(path.read_bytes() + b" ")
    with pytest.raises(ValueError):
        run("verify")
