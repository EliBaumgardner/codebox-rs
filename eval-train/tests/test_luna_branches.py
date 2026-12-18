from dataclasses import replace
import pytest
from rrsi import branches as b, luna_branches as study


def score(n, wins, anchor=3, tokens=100):
    return b.Score((wins,) * n, anchor, tokens, (3 - wins) * n, 0, 1)


class Script:
    def __init__(self, mode="gain"):
        self.bases = []
        self.locked = None
        self.mode = mode

    def propose(self, i, bases, history):
        assert len(history) == 4 * i
        self.bases.append(bases)
        return [b.Attempt(f"{i}{j}", a, str(j)) for j, a in enumerate(bases)]

    def measure(self, stage, i, names):
        n = b.PANELS[stage]
        anchor = 0 if stage == "confirmation" else 3
        if stage == "confirmation":
            assert names == (b.ROOT, self.locked)
        data = {}
        for name in names:
            x = score(n, 1, anchor)
            if name != b.ROOT:
                if name == "10" and self.bases[1][0] != "H0":
                    x = score(n, 3, anchor)
                if self.mode == "protected" and anchor:
                    x = replace(x, protected=2, wrong=x.wrong + 1)
                if self.mode == "cost":
                    x = replace(x, tokens=101)
                if self.mode == "late" and stage == "confirmation":
                    x = replace(x, tokens=101)
                if self.mode == "invalid":
                    x = replace(x, tokens=0)
            data[name] = x
        ids = [(i, stage, t) for t in range(n)]
        if self.mode == "reuse":
            ids = list(range(n))
        return ids, data

    def freeze(self, name):
        assert self.locked is None
        self.locked = name


def test_bound_and_one_generation_inheritance():
    source = Script()
    result = b.tournament(source, "branch_recursive", 0.1)
    assert result["nomination"] and result["finalist"] == "10"
    assert result["trusted"] == "H0" and not result["production"]
    assert source.bases[1] == ("00", "01", "H0", "H0")
    assert result["slots"] == b.LIMIT == 3015
    for lane in ("branch_fixed", "strict_recursive", "strict_fixed"):
        source = Script()
        report = b.tournament(source, lane, 0.1)
        assert source.bases[1] == ("H0",) * 4
        assert report["finalist"] == "H0" and not report["nomination"]


@pytest.mark.parametrize("mode", ["cost", "protected", "late", "reuse", "invalid"])
def test_vetoes(mode):
    s = Script(mode)
    if mode in ("reuse", "invalid"):
        with pytest.raises(ValueError):
            b.tournament(s, "branch_recursive", 0.1)
    else:
        result = b.tournament(s, "branch_recursive", 0.1)
        assert not result["nomination"]
        assert result["signal"] == (mode == "late")


def test_tolerance_only_in_provisional_path():
    sample = {"H0": score(12, 2), "x": score(12, 2)}
    sample["x"] = replace(sample["x"], counts=(1,) + (2,) * 11, wrong=13)
    candidate = b.Attempt("x", "H0", "hypothesis")
    for tolerance, strict, active, passed in [
        (1 / 36, False, True, True),
        (0, False, True, False),
        (0.1, True, True, False),
        (0.1, False, False, False),
    ]:
        keep, _ = b.ranked(
            sample, [replace(candidate, active=active)], tolerance, strict, "screen"
        )
        assert bool(keep) == passed


def test_public_controls_and_reproducible_accounting():
    pool = [(("pass", 101, 1), ("fail", 103, 1), ("missing_edit", 97, 1)) * 2]
    for case in ("enabling", "five", "null", "protected", "invalid"):
        args = pool, case, "draws", 100, 5
        name, r = study.batch(args)
        assert study.batch(args)[1] == r
        for result in r["lanes"].values():
            if case == "invalid":
                assert result["interrupted"] == 5
            else:
                assert 0 < result["max_slots"] <= b.LIMIT
            if case == "protected":
                assert result["finalist"] == 0


def test_native_diagnostic_excludes_changed_binary_and_unmetered_calls():
    from luna_unchanged_block import ARMS, audit

    rows = [
        dict(
            arm=a,
            task="frame_clock",
            repeat=0,
            deduplicate_reads=True,
            observed_tokens=100,
            binary="root",
            seconds=1,
            tokens=100,
            status="pass",
            handoff="answered",
            calls=1,
        )
        for a in ARMS
    ]
    assert audit(rows)["cheapest_ties"] == 4
    for patch in (
        dict(binary="edit"),
        dict(tokens=None),
        dict(deduplicate_reads=False),
        dict(arm="control"),
        dict(status="invalid"),
        dict(calls=30),
    ):
        with pytest.raises(ValueError):
            audit([dict(rows[0], **patch), *rows[1:]])


def test_anchor_instability_and_unknown_safety():
    base = score(12, 1)
    for patch in (
        dict(violation=True),
        dict(tokens=0),
        dict(seconds=float("nan")),
        dict(counts=(1,)),
        dict(missing=-1),
    ):
        with pytest.raises(ValueError):
            replace(base, **patch).validate(12, 1)


def test_validation_blocks_single_loss_despite_positive_total():
    base = score(24, 1)
    candidate = replace(score(24, 3), counts=(0,) + (3,) * 23, wrong=3)
    assert b.lock({"H0": base, "candidate": candidate}) == "H0"


def test_provisional_choice_requires_independent_mechanisms():
    base = score(12, 1)
    items = [b.Attempt("x", "H0", "render"), b.Attempt("y", "H0", "render")]
    keep, why = b.ranked({"H0": base, "x": base, "y": base}, items, 0, False, "screen")
    assert len(keep) == 1 and why["y"]
