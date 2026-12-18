from collections import Counter

import pytest
from rrsi.validation_receipts import AREAS, Pool, Receipt
from slate import CAP, PANELS, POLICIES, PRIMARY, SLOTS, STRESS, Slate, order, scope
import slate_study as study


@pytest.fixture
def pool():
    p = Receipt("pass", 45000, 3, 10)
    m = Receipt("missing_edit", 15000, 1, 3)
    f = Receipt("fail", 42000, 2, 8)
    return Pool({a: [(p,) * 6, (p, m, f, p, f, m)] for a in AREAS})


def test_distinct_blocks_and_exact_accounting(pool):
    s = Slate(pool, 60000000, "broad", "draws", 1)
    for stage, size in PANELS.items():
        raw = s.bank(stage, "H0", False)
        assert sum(map(len, raw)) == 3 * size
    assert set(s.world.grid) == {0, *range(11, 18)}
    assert len({id(v) for v in s.world.grid.values()}) == 8
    for policy in POLICIES:
        assert s.select(policy) == Slate(pool, 60000000, "broad", "draws", 1).select(
            policy
        )


def test_no_different_h0_for_same_panel(pool):
    s = Slate(pool, 60000000, "null", "triples", 9)
    s.policy = "progressive"
    s.bill = Counter()
    a = s.block("screen", 18, ["H0"])["H0"]
    z = s.block("screen", 30, ["H0"])["H0"]
    assert a.counts == tuple(j for i, j in enumerate(z.counts) if i % 5 < 3)
    assert s.bill["slots"] == 150
    assert s.bill["tokens"] == a.tokens + z.tokens


@pytest.mark.parametrize("case", ["protected", "invalid"])
def test_holds_survive_all_schedules(pool, case):
    s = Slate(pool, 60000000, case, "triples", 17)
    for p in POLICIES:
        r = s.select(p)
        assert r["fallback"] and not r["selected"] and not r["wrong_id"]


def test_reservation_stops_incomplete_panels(pool):
    for p in POLICIES:
        r = Slate(pool, CAP, "narrow", "triples", 41).select(p)
        assert r["budget"] and r["fallback"] and r["slots"] == 1
        assert 0 < r["tokens"] <= CAP


def test_no_future_labels_in_rank():
    gains = Counter(a=2, b=5, c=-4)
    cost = Counter(a=400, b=500, c=100)
    assert order("abc", gains, cost, False) == list("bac")
    assert order("abc", gains, cost, True) == list("abc")
    assert scope([1, 1, 2, 2, 3, 3, 4, 4, 5, 5, -1, -1]) == 0


def test_wide_carries_first_cut_to_fresh_block(pool):
    for seed in range(8):
        r = Slate(pool, 60000000, "broad", "draws", seed).select("wide")
        assert r["target_screen"] == r["target_recheck"] == r["target_validated"]


def test_identity_randomized_before_scoring(pool):
    for seed in range(8):
        w = Slate(pool, 60000000, "narrow", "draws", seed)
        assert w.outcome(w.good, "screen")[0] == (0.15, 0, 0, 0, 0, 0.15)
        miss = Slate(pool, 60000000, "wrong_scope", "draws", seed)
        assert miss.good == w.good
        assert sum(miss.outcome(miss.good, "screen")[0]) == pytest.approx(0.30)
        assert scope(miss.outcome(miss.good, "screen")[0]) == 0


def test_meter_and_funnel(pool):
    for case in PRIMARY + STRESS:
        key = "draws/" + case
        args = key, pool, 60000000, 300, 2
        _, data = study.batch(args)
        for r in data["totals"].values():
            assert r["selected"] + r["wrong_id"] + r["fallback"] == 2
            assert (
                r["selected"]
                <= r["target_validated"]
                <= r["target_recheck"]
                <= r["target_screen"]
                <= 2
            )
            assert r["slots"] <= 2 * SLOTS and r["tokens"] <= 120000000


def test_intervals_and_separation():
    ranges = sorted(
        (k, k + n) for phase in study.PHASES for k, n in study.schedule(phase).values()
    )
    assert all(a[1] <= z[0] for a, z in zip(ranges, ranges[1:]))
    with pytest.raises(ValueError):
        study.interval(4, 3, 5)
    assert study.interval(2000, 1000, 5000)["lower"] > 0


def test_immutable_audited_phases(tmp_path, pool, monkeypatch):
    monkeypatch.setattr(
        study,
        "inputs",
        lambda *a: (
            {
                g: (pool, 60000000)
                for g in ("triples", "draws", "conditional", "uncensored")
            },
            dict(old_cap=60000000, new_cap=60000000),
        ),
    )
    monkeypatch.setattr(study, "SIZES", (1, 1))
    monkeypatch.setattr(study, "STRESS_N", 1)

    class Local:
        def __init__(self, **kwargs):
            pass

        def __enter__(self):
            return self

        def __exit__(self, *a):
            pass

        def map(self, fn, jobs):
            return map(fn, jobs)

    monkeypatch.setattr(study, "ProcessPoolExecutor", Local)
    out = tmp_path / "run"

    def call(p):
        return study.run(p, None, None, out)

    call("freeze")
    with pytest.raises(FileNotFoundError):
        call("replicate")
    call("compare")
    with pytest.raises(ValueError):
        call("compare")
    call("replicate")
    assert not call("verify")["authority"]
    f = out / "compare.json"
    f.write_bytes(f.read_bytes() + b" ")
    with pytest.raises(ValueError):
        call("verify")


def test_reserved_stays_balanced_and_never_buys_more_slots(pool):
    from slate_budget import Reserve, POLICIES as variants

    for case in ("broad", "protected", "invalid", "narrow", "hidden"):
        for seed in range(4):
            s = Reserve(pool, 44000000, case, "draws", seed)
            bills = {p: s.run(p, 44000000) for p in variants}
            assert bills["reserve"]["slots"] <= 900
            for p in ("leaders", "progressive", "wide"):
                if not bills[p]["budget"]:
                    for k in ("selected", "fallback", "wrong_id", "tokens", "slots"):
                        assert bills[p][k] == bills["free_" + p][k]
            if case in ("protected", "invalid"):
                assert all(bills[p]["fallback"] for p in variants)


def test_rationing_study_has_new_seeds():
    import slate_budget as follow

    schedules = [
        (a, a + n)
        for s in (study, follow)
        for p in s.PHASES
        for a, n in s.schedule(p).values()
    ]
    ordered = sorted(schedules)
    assert all(old[1] <= new[0] for old, new in zip(ordered, ordered[1:]))
