from pathlib import Path
import pytest
from promotion.common import write, digest
from rrsi import controller as c, readiness, qualification, transport, build
from test_rrsi import setup_study, rows, FakeBroker


def development(tmp):
    s = setup_study(tmp)
    s["plan"]["tasks"] = [t for t in s["plan"]["tasks"] if t["split"] != "val"]
    del s["plan"]["arms"]["milestone"]
    s["config"].update(
        version=2,
        id="scripted",
        scope="development",
        policies=["paired"],
        resources=dict(ram=1, scratch=1, retained=1),
        useful=0.05,
        noninferiority=0.02,
        saving=0.1,
    )
    limits = dict(calls=100000, trials=100000, seconds=1000000, tokens=100000000)
    s["config"]["budgets"] = dict(root=limits.copy(), lane=limits.copy())
    s.update(
        lanes=dict(paired_recursive="paired", paired_fixed="paired"),
        private=None,
        research=[],
        qualification=str(tmp / "qualification"),
        root_check=str(tmp / "check"),
    )
    return s


def unchanged(s):
    panel = s["plan"]["tasks"]
    data = rows(panel, dict(baseline=(1, 1), control=(1, 1)))
    for r in data:
        r.update(calls=1, seconds=0.1)
        if r["task"].startswith("anchor"):
            r.update(status="pass", passed=True)
    return data, ["root-" + str(i) for i in range(len(data))]


def test_root_rejects_unknown_cost_unstable_anchor_and_reused_ids(tmp_path):
    s = development(tmp_path)

    def derive(data, ids):
        return readiness.derive(s["plan"], data, ids, s["config"]["budgets"]["root"])

    data, ids = unchanged(s)
    assert derive(data, ids)["tolerance"] == 0
    with pytest.raises(ValueError):
        derive(data, ids[1:] + ids[1:2])
    with pytest.raises(ValueError):
        derive(data[:-1], ids)
    data[-1].update(passed=False, status="fail")
    with pytest.raises(ValueError, match="unstable"):
        derive(data, ids)
    data[-1].update(tokens=None)
    with pytest.raises(ValueError):
        derive(data, ids)


def test_admission_before_proposal(tmp_path, monkeypatch):
    study = development(tmp_path)
    monkeypatch.setattr(
        transport, "connection", lambda *a: pytest.fail("provider invoked")
    )
    assert c.preflight(study)["release"] and not c.preflight(study)["holds"]
    with pytest.raises(FileNotFoundError):
        c.run_v2(study, tmp_path / "out", collect=True)
    study["config"]["budgets"]["lane"]["calls"] = 1
    assert c.run_v2(study, tmp_path / "out")["holds"]
    assert not (tmp_path / "out").exists()


@pytest.mark.parametrize("reject_all", [False, True])
def test_development_from_receipts_no_manual_winner(tmp_path, monkeypatch, reject_all):
    s = development(tmp_path)
    proof = Path(s["qualification"])
    write(proof / "protocol.json", dict(design=dict(tolerance=0)))
    monkeypatch.setattr(qualification, "verify", lambda *a: dict(selected=["paired"]))
    monkeypatch.setattr(c, "consume", lambda *a: pytest.fail("private access"))
    p = s["plan"]
    p.update(
        cli={},
        image="mock",
        model="gpt-6-luna",
        reasoning_effort="low",
        transport_digest="mock",
        evaluator="mock",
    )
    s["snapshot"] = {"builds": ["H0", "rebuild"]}
    data, ids = unchanged(s)

    def fake(plan, out, replay=False):
        if not replay:
            for index, rid in enumerate(ids):
                folder = out / "trials" / str(index) / "0"
                folder.mkdir(parents=True)
                write(folder / "usage.jsonl", dict(response_id=rid))
        return data

    monkeypatch.setattr(readiness.campaign, "_run", fake)

    def controls(plan, task, out):
        out.mkdir()
        return {}

    monkeypatch.setattr(readiness, "controls", controls)
    host = FakeBroker()
    monkeypatch.setattr(transport, "connection", lambda p: host)

    def measure(self, label, bucket, panel, arms, seed):
        assert bucket in s["lanes"]
        bad = reject_all or label.split("/")[1] == "1"
        return rows(
            panel, {a: ((0 if bad else 3), 1) if a == "child" else (1, 2) for a in arms}
        )

    monkeypatch.setattr(c.Runtime, "measure", measure)
    from rrsi import lineage

    event = lineage.Journal.once

    def crash(j, name, *args):
        result = event(j, name, *args)
        if name == "paired_recursive/1/decision":
            raise RuntimeError("crash")
        return result

    monkeypatch.setattr(lineage.Journal, "once", crash)
    out = tmp_path / "search"
    with pytest.raises(RuntimeError, match="crash"):
        c.run_v2(s, out, collect=True)
    monkeypatch.setattr(lineage.Journal, "once", event)
    result = c.run_v2(s, out)
    assert result["usage"]["root"]["calls"] == len(ids)
    assert not result["production"] and not (out / "finalists.json").exists()
    assert result["states"]["paired_fixed"]["parent"] == "H0"
    assert result["states"]["paired_recursive"]["accepted"] == (
        [] if reject_all else ["paired_recursive_0", "paired_recursive_2"]
    )
    assert host.calls == 18
    monkeypatch.setattr(
        transport, "connection", lambda p: pytest.fail("duplicate dispatch")
    )
    assert c.run_v2(s, out, replay=True) == result
    s["config"]["budgets"]["lane"]["calls"] += 1
    with pytest.raises(ValueError, match="changed study"):
        c.run_v2(s, out)
    data[0]["tokens"] += 1
    with pytest.raises(ValueError, match="inputs changed"):
        readiness.check(s)


def test_load_baseline_only_and_exclude_private(tmp_path, monkeypatch):
    s = development(tmp_path)
    root = Path(s["source"])
    binary = tmp_path / "H0"
    binary.write_bytes(b"deduplicate-reads")
    binary.chmod(0o755)

    def fixture(name, split):
        path = tmp_path / name
        for folder in ("workspace", "hidden", "solution"):
            (path / folder).mkdir(parents=True)
            (path / folder / "test.cpp").write_text(name + folder)
        write(
            path / "task.json",
            dict(
                task_id=name,
                split=split,
                language="cpp",
                prompt="Fix",
                test_command="false",
            ),
        )
        return dict(folder=name, family=name, editable=["test.cpp"])

    plan = dict(
        transport="rrsi-cli",
        cli=dict(version="mock", host_sha256="1" * 64, cli_sha256="2" * 64),
        image="worker",
        model="gpt-6-luna",
        reasoning_effort="low",
        revision="gpt-6-luna",
        objective="quality",
        arms=dict(baseline=dict(binary="H0")),
        tasks=[fixture("a", "evolve"), fixture("b", "retention")],
        repeats=3,
        timeout=30,
        token_cap=5000,
        max_trials=12,
        alpha=0.05,
        seed=42,
    )
    write(tmp_path / "plan.json", plan)
    archive = tmp_path / "evidence.json"
    write(
        archive,
        dict(
            records=[
                dict(
                    key=str(i),
                    case=str(i),
                    family=str(i),
                    arm="old",
                    status="missing_edit",
                    mechanism="missing_edit",
                    facts={},
                )
                for i in range(2)
            ]
        ),
    )
    builds = {
        k: dict(source=build.identity(root), sha256=digest(binary))
        for k in ("H0", "rebuild")
    }
    write(
        tmp_path / "snapshot.json",
        dict(
            version=2,
            toolchain="mock",
            builds=builds,
            deduplicate_reads=True,
            restart_reads=False,
        ),
    )
    cfg = s["config"]
    del cfg["planning_gain"]
    cfg.update(
        plan="plan.json",
        snapshot="snapshot.json",
        source="root",
        binary_digest=digest(binary),
        evidence=archive.name,
        evidence_digest=digest(archive),
        blocks=[[fixture(f"f{i}", "evolve")] for i in range(3)],
        qualification="proof",
        root_check="check",
        provider_revision="opaque",
    )
    spec = tmp_path / "study.json"
    write(spec, cfg)
    monkeypatch.setattr(c.campaign.subprocess, "check_output", lambda *a, **kw: "image")
    assert c.load(spec)["private"] is None
    assert c.load(spec)["plan"]["scoring"] == "verified-delivery-v1"
    with pytest.raises(ValueError):
        c.campaign.plan_from(tmp_path / "plan.json")
    write(spec, dict(cfg, private="nonexistent"), replace=True)
    with pytest.raises(ValueError, match="scope"):
        c.load(spec)
    write(spec, cfg, replace=True)
    binary.write_bytes(b"changed")
    with pytest.raises(ValueError, match="root"):
        c.load(spec)


def test_manifest_schema_matches_parser():
    from rrsi import study
    from promotion.common import read

    schema = read(Path(study.__file__).with_name("study.schema.json"))
    assert set(schema["required"]) == study.FIELDS
    assert set(schema["properties"]) == study.FIELDS | {
        "private",
        "target_families",
        "finalist",
    }


def test_reserve_maximum_and_separate_power(tmp_path):
    from test_rrsi import tasks

    s = development(tmp_path)
    s["plan"]["tasks"] = tasks("dev", 11) + tasks("protected", 1, "retention")
    s["blocks"] = [tasks(f"round{i}_", 12) for i in range(3)]
    s["config"]["policies"] = ["paired", "hybrid"]
    s["lanes"].update(hybrid_recursive="hybrid", hybrid_fixed="hybrid")
    check = c.preflight(s)
    assert not check["holds"] and check["decisions"] == 12 and check["looks"] == 18
    assert check["reservations"]["lane"] * 4 == 2592
    assert check["solver_total"] == 2592 + 72
    s["config"]["scope"] = "research"
    s["plan"]["tasks"] += tasks("val", 30, "val")
    s["research"] = tasks("unopened", 12, "heldout")
    for k in ("research", "validation"):
        s["config"]["budgets"][k] = s["config"]["budgets"]["lane"].copy()
    assert "insufficient independent research power" in c.preflight(s)["research"]
    assert not c.preflight(s)["development"]


def test_study_cannot_fund_two_outputs(tmp_path):
    from rrsi import lineage

    study = development(tmp_path)
    frozen = dict(study=study, qualification="checked", root_check="root")
    with lineage.exclusive(tmp_path / "run", frozen) as journal:
        assert journal.rows[0]["data"]["qualification"] == "checked"
    with (
        pytest.raises(ValueError, match="already reserved"),
        lineage.exclusive(tmp_path / "another", frozen),
    ):
        pytest.fail("second output")
    study["config"]["id"] = "renamed"
    with (
        pytest.raises(ValueError, match="already reserved"),
        lineage.exclusive(tmp_path / "new", frozen),
    ):
        pytest.fail("renamed work")


def test_failed_dispatch_records_cost_without_using_new_run_path(tmp_path):
    from rrsi.__main__ import main

    spec = tmp_path / "invalid.json"
    write(spec, dict(version=1))
    main(["run", str(spec), str(tmp_path / "out")])
    assert not (tmp_path / "out").exists()
    from promotion.common import read

    hold = read(next((tmp_path / "out.holds").glob("*.json")))
    assert hold["recorded_usage"] == {} and hold["decision"] == "retain"
