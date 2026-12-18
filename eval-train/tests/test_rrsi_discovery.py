import json
from collections import Counter
from random import Random

import pytest
from paired import rule
from rrsi import branches as b, discovery as f, discovery_study as study
from rrsi.validation_receipts import AREAS, Pool, Receipt


@pytest.fixture
def pool():
    p = Receipt("pass", 42000, 3, 30)
    m = Receipt("missing_edit", 15000, 1, 7)
    w = Receipt("fail", 50000, 3, 40)
    return Pool({area: [(p,) * 6, (p, m, w, w, p, p)] for area in AREAS})


def test_magnitude_test_matches_legacy_including_floor():
    rng = Random(912866)
    for n in (6, 24, 48, 300):
        for _ in range(60):
            d = rng.choices([-2, -1, 0, 1, 2], k=n)
            assert f.paired_gain(d) == (rule.screen(d, 3, 0.05, True) == "gain")
    assert f.paired_gain([1] * 1260)
    assert not f.paired_gain([0] * 1260)
    assert not f.paired_gain([1] * 10 + [0] * 1250)
    assert f.paired_gain([1] * 670 + [-1] * 590)
    with pytest.raises(ValueError):
        f.paired_gain([True] * 24)


@pytest.mark.parametrize(
    "args", [(12, 13, True, True), (12, 12, False, True), (12, 12, True, False)]
)
def test_final_veto(args):
    g = [[1] * 50 for _ in AREAS]
    assert f.decide(g, 12, 12, True, True)["nominated"]
    assert not f.decide(g, *args)["nominated"]
    g[2] = [-1] * 50
    verdict = f.decide(g, 12, 12, True, True)
    assert verdict["signal"] and not verdict["nominated"]
    for bad in (g[:-1], g + [[]], g[:-1] + [[]]):
        with pytest.raises(ValueError):
            f.decide(bad, 12, 12, True, True)
    with pytest.raises(ValueError):
        f.decide(g, None, 1, True, True)
    with pytest.raises(ValueError):
        f.decide(g, 1, 1, None, True)


def test_ranking_never_buys_through_protection():
    def score(x, p=3):
        return b.Score((x,) * 24, p, 100, 3 - p + 24 * (3 - x), 0, 1)

    rows = {"H0": score(1), "c0_0": score(2), "c1_0": score(3)}
    archive = [b.Attempt(k, "H0", "x") for k in ["c0_0", "c0_1", "c1_0"]]

    def measure(stage, i, items):
        assert stage == "validation" and [x.name for x in items] == ["c0_0", "c1_0"]
        return rows

    history = Counter(c0_0=30)
    assert f.Rank(history, False).select(archive, measure) == "c1_0"
    assert f.Rank(history, True).select(archive, measure) == "c0_0"
    for x in (score(2, 2), score(1)):
        rows["c0_0"] = x
        assert f.Rank(history, True).select(archive, measure) == "c1_0"


def test_distinct_protected_families_are_the_unit():
    class Count:
        def binomialvariate(self, n, p):
            self.n = n
            return 1

    rng = Count()
    assert f.risks("cluster", rng, 540) == (True, False) and rng.n == 90
    assert f.risks("intermittent", rng, 540) == (True, False) and rng.n == 1620


def test_price_freeze_and_cache(pool):
    w = f.Discovery(pool, "save10", 123, "draws")
    with pytest.raises(ValueError):
        w.additional(1, 420, "c0_0")
    price = [f.guard_price(pool, m) for _, m in f.BLOCKS]
    assert sum(x["slots"] for x in price) == 3240
    assert [
        1065 + 6 * (300 + sum(x + y for x, y in f.BLOCKS[:i])) for i in (1, 2, 3)
    ] == list(f.CAPS)
    t = w.calibrate()
    assert w.root_bill["slots"] == 72
    for i in range(12):
        w = f.Discovery(pool, "save10", i, "draws")
        r = w.run(t, True, price)
        if w.locked != b.ROOT:
            assert r[-1]["slots"] - r[0]["slots"] == f.CAPS[2] - f.CAPS[0]
            assert w.more[1].seed != w.more[2].seed
            assert w.more[1].locked == w.more[2].locked == w.locked
            assert r == w.run(t, True, price)
            return
    pytest.fail("never confirmed")


def test_bounds_and_seed_separation():
    assert 0 < study.bound(0, 5000, True) < 0.01
    assert study.bound(0, 5000, False) == 0
    assert study.bound(5000, 5000, True) == 1
    assert study.bound(4500, 5000, False) < 0.9 < study.bound(4500, 5000, True)
    with pytest.raises(ValueError):
        study.bound(-1, 5000, True)
    intervals = sorted(
        (start + offset, start + n + offset)
        for p in study.PHASES
        for start, n in study.schedule(p).values()
        for offset in (0, 10**9, 2 * 10**9)
    )
    assert all(a[1] <= z[0] for a, z in zip(intervals, intervals[1:]))


def test_seals_and_replay(tmp_path, pool, monkeypatch):
    path = tmp_path / "run"
    info = tmp_path / "inputs.json"
    old = tmp_path / "ledger.json"
    old.write_text("[]")
    info.write_text(json.dumps({"inputs": {"ledger": str(old)}}))
    monkeypatch.setattr(study, "load", lambda *a: (pool, {}))
    monkeypatch.setattr(study, "SIZE", dict(compare=1, replicate=1))
    monkeypatch.setattr(study, "N_STRESS", 1)

    class Serial:
        def __init__(self, **kw):
            pass

        def __enter__(self):
            return self

        def __exit__(self, *a):
            pass

        def map(self, fn, jobs):
            return map(fn, jobs)

    monkeypatch.setattr(study, "ProcessPoolExecutor", Serial)

    def run(p):
        return study.run(p, info, None, path)

    run("freeze")
    with pytest.raises(FileNotFoundError):
        run("replicate")
    run("compare")
    with pytest.raises(ValueError):
        run("compare")
    run("replicate")
    assert run("verify")["live_search"] is False
    p = path / "compare.json"
    p.write_bytes(p.read_bytes() + b" ")
    with pytest.raises(ValueError):
        run("verify")
