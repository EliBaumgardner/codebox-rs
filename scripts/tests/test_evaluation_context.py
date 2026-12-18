from hashlib import sha256
from importlib.util import module_from_spec, spec_from_file_location
import json
from pathlib import Path

import pytest

spec = spec_from_file_location(
    "evaluation_context", Path(__file__).parents[1] / "evaluation-context.py"
)
ctx = module_from_spec(spec)
spec.loader.exec_module(ctx)


def test_parallel_same_day_updates_and_historical_queries(tmp_path):
    rows = [
        dict(id="root", decision="initial", date="2026-12-17"),
        dict(
            id="release",
            decision="new default",
            date="2026-12-17",
            updates={"release": "release"},
        ),
        dict(
            id="screen",
            decision="provisional only",
            date="2026-12-17",
            extends="root",
            reviewed_through="root",
            updates={"screen": "screen"},
        ),
    ]
    visible = ctx.overview(rows, tmp_path, {})
    assert not visible["alerts"]
    assert [row["id"] for row in visible["records"]] == ["screen", "release", "root"]
    history = ctx.overview(rows, tmp_path, {}, "screen")
    assert (history["shown"], history["total"]) == (2, 3)
    assert {t["id"] for t in history["topics"]} == {"release", "screen"}
    rows.append(dict(id="new", decision="fresh", date="2026-12-17"))
    review = ctx.overview(rows, tmp_path, {})
    assert review["latest"] == "new" and "new" in review["alerts"][0]
    rows[-1].update(updates={"screen": "new"})
    assert {t["id"] for t in ctx.overview(rows, tmp_path, {})["topics"]} == {
        "new",
        "release",
    }


def test_partial_replacement_and_disconnected_bad_edges(tmp_path):
    rows = [
        dict(id="old", decision="stay", updates={"one": "old"}),
        dict(
            id="edit",
            decision="change",
            supersedes="old",
            supersession_scope="just the cap",
        ),
    ]
    current = ctx.overview(rows, tmp_path, {})
    assert current["supersessions"]["old"][0]["scope"] == "just the cap"
    assert any("supersession" in s for s in current["alerts"])
    for bad in [
        dict(id="new", related="missing"),
        dict(id="old"),
        dict(id="new", extends="new"),
        dict(id="new", updates={"test": "absent"}),
    ]:
        with pytest.raises(ValueError):
            ctx.context(rows + [bad], "old")


def test_current_measure_requires_matching_code_and_unchanged_report(tmp_path):
    root = tmp_path / "results"
    root.mkdir()
    out = root / "sample.json"
    versions = dict(controller="A", qualification="B")
    data = dict(
        design=versions,
        starts_per_case=10,
        pooled={"case": {"policy": {"first": dict(count=2, mc95=[0.05, 0.51])}}},
        replications={"case": [{"policy": {"first": 1}}, {"policy": {"first": 1}}]},
    )
    out.write_text(json.dumps({"result": data}))
    measure = dict(
        file="results/sample.json",
        sha256=sha256(out.read_bytes()).hexdigest(),
        show=[["confirmed", "case", "policy", "first"]],
    )
    rows = [
        dict(
            id="one",
            decision="simulation",
            updates={"quality": "one"},
            measurement=measure,
            evidence=measure["file"],
        )
    ]
    valid = ctx.overview(rows, tmp_path, versions)
    assert (
        not valid["alerts"] and "2/10" in valid["topics"][0]["measurement"]["rates"][0]
    )
    for key in versions:
        stale = ctx.overview(rows, tmp_path, dict(versions, **{key: "new"}))
        assert (
            key in stale["alerts"][0] and not stale["topics"][0]["measurement"]["rates"]
        )
    (root / "pending.json").write_text("{}")
    assert "pending.json" in ctx.overview(rows, tmp_path, versions)["alerts"][0]
    out.write_text("{}")
    assert "digest changed" in str(ctx.overview(rows, tmp_path, versions)["alerts"])
    out.unlink()
    assert "missing" in str(ctx.overview(rows, tmp_path, versions)["alerts"])
