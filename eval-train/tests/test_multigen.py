"""Development acceptance must not imply admission, deployment, or hidden dispatch."""

import json
from pathlib import Path
from types import SimpleNamespace
import pytest
from promotion.common import fingerprint, read
from rrsi import controller, lineage, refine, study, simulation, transport
from rrsi import parent_policy as pp
from rrsi.validation_receipts import AREAS, Pool, Receipt
from rrsi.winner import Grade


def config():
    return study.refinement_plan(read(Path(__file__).parents[1] / "guide/multigen-offline.json"))


def fixture():
    p = Pool(
        {
            a: [
                tuple(Receipt("pass" if i % 3 or j else "fail", 100, 1, 2) for i in range(6))
                for j in range(2)
            ]
            for a in AREAS
        }
    )
    p.overruns = (False, True)
    return p


def panel(n, old, child, root, common=False, protected=True):
    def grade(k):
        return Grade(tuple([k] * n), 100, protected)

    grades = dict(parent=grade(old), child=grade(child), baseline=grade(root))
    if common:
        grades["best"] = grade(old)
    return pp.Panel(AREAS * (n // 6), grades)


def vote(fresh, **options):
    state = dict(accepted=["A"], parent="A", best="A", high=0.66)
    params = dict(
        policy="immediate",
        check="weakest",
        alpha=0.05 / 12,
        tolerance=0.10,
        margin=0.05,
        inherit=True,
        can_extend=True,
    )
    params.update(options)
    return pp.decide(state, "B", panel(12, 2, 2, 1, True), fresh, None, **params)


def test_never_accept_gain_over_start_when_parent_better():
    record = vote(panel(12, 3, 2, 1))
    assert not record["accepted"] and record["state"]["parent"] == "A"
    assert vote(panel(12, 1, 2, 1))["state"]["parent"] == "B"
    assert vote(panel(12, 1, 2, 1), inherit=False)["state"]["parent"] == "A"


def test_one_followup_and_hard_veto():
    almost = panel(12, 1, 1, 1)
    almost.grades["child"] = Grade((2,) + (1,) * 11, 100)
    assert vote(almost, policy="followup")["provisional"]
    assert not vote(almost, policy="followup", can_extend=False)["provisional"]
    assert not vote(almost)["provisional"]
    almost.grades["child"] = Grade((2,) * 12, 100, False)
    result = vote(almost, policy="followup")
    assert not result["accepted"] and not result["provisional"]
    assert "protected" in result["reasons"]


def test_price_and_area_bounds():
    equal = panel(12, 1, 2, 1)
    equal.grades["child"] = Grade((2,) * 12, 200)
    assert vote(equal)["accepted"]
    equal.grades["child"] = Grade((2,) * 12, 201)
    assert "price" in vote(equal, policy="followup")["reasons"]
    assert not vote(panel(12, 1, 2, 1), check="retention")["accepted"]
    assert vote(panel(120, 1, 3, 1), check="retention")["accepted"]
    assert not vote(panel(6, 1, 3, 1))["accepted"]
    assert vote(panel(12, 1, 2, 1), alpha=2**-12)["accepted"]


def block(tag, arms, counts, common=False):
    tasks = [
        dict(id=tag + str(i), family=tag + str(i), area=a, protected=False)
        for i, a in enumerate(AREAS * 2)
    ]
    if common:
        tasks.append(dict(id="stable", family="stable", area="api", protected=True))
    rows = []
    for t in tasks:
        for j in range(3):
            for a, k in zip(arms, counts, strict=True):
                ok = t["protected"] or j < k
                rows.append(
                    dict(
                        task=t["id"],
                        arm=a,
                        repeat=j,
                        tokens=100,
                        passed=ok,
                        verified_delivery=ok,
                        status="pass" if ok else "fail",
                        receipt=True,
                    )
                )
    return tasks, rows


def test_native_receipts_and_replay_after_interruption(tmp_path):
    a, b, c = [fingerprint(i) for i in range(3)]
    inputs = []
    for i, (name, parent, k) in enumerate(((a, "H0", 2), (b, a, 0), (c, a, 3))):
        old = 1 if parent == "H0" else 2
        inputs.append(
            dict(
                sha256=name,
                base=parent,
                parent=parent,
                best=parent,
                common=block("common", (*pp.ARMS, "best"), [old, k, 1, old], True),
                fresh=block("fresh" + str(i), pp.ARMS, [old, k, 1]),
            )
        )
    validation = block("val", ["H0", a, c], [1, 2, 3])
    d = dict(
        alpha=0.05,
        margin=0.05,
        tolerance=0.1,
        rounds=3,
        common=12,
        primary=12,
        check="weakest",
        recheck=0,
    )

    def play(interrupt=False):
        with lineage.exclusive(tmp_path, d) as journal:
            replay = pp.Replay(1 / 3, inputs, validation, journal)
            original = replay.freeze

            def freeze(i, base):
                if interrupt and i == 2:
                    raise InterruptedError()
                return original(i, base)

            replay.freeze = freeze
            result = controller.evolve(
                replay, 1 / 3, 0.1, offline=dict(design=d, policy="immediate", recursive=True)
            )
            return journal.finish(result)

    with pytest.raises(InterruptedError):
        play(True)
    result = play()
    assert result["finalist"] == c and result["accumulated"]
    assert result["rounds"][2]["base"] == a and result["usage"] == {}
    assert play() == result
    inputs[1]["fresh"][1][0]["tokens"] += 1
    with pytest.raises(ValueError):
        play()


def test_reject_duplicate_or_invalid_rows():
    tasks, rows = block("f", pp.ARMS, [1, 2, 1])
    with pytest.raises(ValueError):
        pp.Panel.verified(tasks, rows + [rows[0]], 200000)
    rows[0]["verified_delivery"] = False
    with pytest.raises(ValueError):
        pp.Panel.verified(tasks, rows, 200000)


def test_offline_manifest_and_cost():
    spec = config()
    assert study.refinement_price(spec, spec["designs"][0], 3)["search_assignments"] == 2592
    assert not study.refinement_price(spec, spec["designs"][0], 100)["attainable"]
    with pytest.raises(ValueError):
        study.refinement_plan(dict(spec, private="no"))
    spec["designs"][1]["ceiling"] -= 1
    with pytest.raises(ValueError):
        study.refinement_plan(spec)


def test_refine_replay_no_dispatch(tmp_path, monkeypatch):
    spec = dict(config(), starts=2, max_searches=100)
    p = tmp_path / "manifest.json"
    p.write_text(json.dumps(spec))
    (tmp_path / "ledger.json").write_text("[]")
    args = SimpleNamespace(protocol=p, manifest=p, out=tmp_path / "out", inventory=tmp_path, jobs=1)
    monkeypatch.setattr(refine.winner_study, "controls", lambda *_: (fixture(), "audited"))
    monkeypatch.setattr(transport, "broker", lambda: pytest.fail("dispatch"))
    first = refine.run(args)
    assert first["seeds"] == 100 and not first["live_search"] and not first["production"]
    assert refine.run(args) == first
    trace = next((args.out / "trajectories").glob("*.gz"))
    trace.write_bytes(b"bad")
    with pytest.raises(ValueError, match="digest"):
        refine.run(args)
    p.write_text(json.dumps(dict(spec, seed=111)))
    with pytest.raises(ValueError):
        refine.run(args)


def test_equal_finalist_ranking():
    grades = {"H0": Grade((1,), 100), "A": Grade((3,), 190), "B": Grade((2,), 100)}
    assert pp.finalist(["B", "A"], grades) == "A"
    assert pp.finalist([], {"H0": grades["H0"]}) == "H0"
    with pytest.raises(ValueError):
        pp.finalist(["A"], grades)


def test_trajectory_veto_and_pairing():
    spec = config()
    cfg = dict(
        spec["designs"][0],
        protocol=spec["version"],
        rounds=3,
        alpha=0.05,
        tolerance=0.09,
        margin=0.05,
        validation=12,
        generator="triples",
    )
    pool = fixture()
    a = simulation.trial(pool, cfg, "protected", 3, 1)
    assert all(not q["first"] and not q["accumulated"] for q in a.values())
    assert simulation.trial(pool, cfg, "protected", 3, 1) == a
    assert all(
        q["stopped"] == "unsettled" for q in simulation.trial(pool, cfg, "invalid", 3, 1).values()
    )


def test_simulator_and_native_rows_agree_on_decision():
    common = block("retention", (*pp.ARMS, "best"), [2, 2, 1, 2], True)
    fresh = block("unseen", pp.ARMS, [1, 2, 1])
    ctrl = pp.Panel.verified(*common, 200000, common=True)
    sample = pp.Panel.verified(*fresh, 200000)
    state = dict(accepted=["A"], parent="A", best="A", high=0.66)
    scripted = pp.decide(
        state,
        "B",
        ctrl,
        sample,
        None,
        policy="immediate",
        check="weakest",
        alpha=0.05 / 12,
        tolerance=0.10,
        margin=0.05,
        inherit=True,
        can_extend=False,
    )
    assert scripted == vote(panel(12, 1, 2, 1))


def test_area_damage_and_recheck_assignment():
    fresh = panel(12, 1, 3, 1)
    fresh.grades["child"] = Grade(((0,) + (3,) * 5) * 2, 100)
    assert pp.allocate(fresh, "weakest", 2) == ("api", "api")
    assert pp.allocate(fresh, "balanced", 6) == AREAS
    assert pp.allocate(fresh, "uncertain", 4) == ("api", "api", "audio", "audio")
    damaged = pp.Panel(("api",), {a: Grade((int(a != "child"),), 100) for a in pp.ARMS})
    state = dict(accepted=[], parent="H0", best="H0", high=0.5)
    result = pp.decide(
        state,
        "A",
        panel(12, 1, 3, 1, True),
        fresh,
        damaged,
        policy="followup",
        check="weakest",
        alpha=0.05,
        tolerance=0.10,
        margin=0.05,
        inherit=True,
        can_extend=True,
    )
    assert "area harm" in result["reasons"] and not result["provisional"]


def test_refine_not_an_authorized_runtime():
    with pytest.raises(ValueError, match="offline"):
        controller.evolve(object(), 0, 0.1, offline={})
    with pytest.raises(ValueError):
        study.refinement_plan(dict(config(), version=2))
    with pytest.raises(ValueError):
        study.refinement_plan(dict(config(), alpha=0.1))


def test_reservation_rejects_overlap(tmp_path):
    with lineage.exclusive(tmp_path, {}) as j:
        source = pp.Replay(0.5, [], None, j)
        source.consume(([dict(id="one", family="1", case="a")], []))
        with pytest.raises(ValueError, match="starter"):
            source.consume(([dict(id="two", family="2", case="a")], []))
        with pytest.raises(ValueError, match="family"):
            source.consume(([dict(id="one", family="1", case="b")], []))


@pytest.mark.parametrize(
    "case", ["mixed", "hidden", "sustained", "enabling", "null", "protected", "intermittent"]
)
def test_staged_cost_preserves_decisions(case):
    a = config()
    pool = fixture()
    for gen in ("triples", "draws"):
        d = dict(
            a["designs"][0],
            protocol=a["version"],
            rounds=3,
            alpha=0.05,
            tolerance=0.09,
            margin=0.05,
            validation=12,
            generator=gen,
        )
        regular = simulation.trial(pool, d, case, 3, 7)
        staged = simulation.trial(pool, dict(d, staged=True), case, 3, 7)
        for lane, expected in regular.items():
            got = staged[lane]
            for key in ("unsafe", "first", "accumulated", "observed", "chosen", "last", "path"):
                assert got[key] == expected[key]
            for x, y in zip(got["rounds"], expected["rounds"], strict=True):
                for field in ("name", "parent", "base", "accepted", "provisional"):
                    assert x[field] == y[field]
            assert got["usage"]["tokens"] <= expected["usage"]["tokens"]
            if case == "protected" and not lane.startswith("paired"):
                assert got["usage"]["trials"] == 3 * 84


def test_staged_defers_root_even_for_positive_unproved_gain():
    class Provider:
        def common_panel(self, *args):
            return panel(6, 2, 2, 2, True)

        def pair_panel(self, *args):
            return pp.Panel(
                AREAS * 2, {"parent": Grade((1,) * 12, 1), "child": Grade((1,) * 11 + (2,), 1)}
            )

        def complete_panel(self, i, partial):
            return pp.Panel(partial.areas, dict(partial.grades, baseline=Grade((2,) * 12, 1)))

    args = (
        Provider(),
        0,
        "C",
        dict(parent="H0", best="H0", high=0.66),
        dict(common=6, primary=12, alpha=0.05, rounds=3, tolerance=0.1),
    )
    assert pp.staged_panels(*args, False)[2] == "quality unresolved"
    assert pp.staged_panels(*args, True)[2] is None
