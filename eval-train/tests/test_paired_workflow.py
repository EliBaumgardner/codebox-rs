"""Exercise the loop, including the branch that schedules additional paid repetitions."""

from pathlib import Path

import pytest
from eval_suite import campaign
from luna import cli_study
from paired import rule, run
from paired_results import paired_summary
from drive_paired import recipe


@pytest.mark.parametrize(
    "wins,expected,outcome", [(16, 3, "gain"), (1, 6, "inconclusive"), (0, 3, "futility")]
)
def test_bounded_loop(tmp_path, monkeypatch, wins, expected, outcome):
    tasks = [dict(id=str(i), family=str(i), area="audio") for i in range(16)]
    p = dict(
        tasks=tasks,
        jobs=4,
        seed=134,
        looks=rule.STANDARD,
        timeout=240,
        wall_seconds=2700,
        proposals=1,
        schedule=run.schedule(tasks, rule.STANDARD, 134),
    )
    (tmp_path / "delivery").mkdir()
    campaign.write(
        tmp_path / "delivery.json",
        dict(plan=campaign.fingerprint(p), receipt=campaign.fingerprint({})),
    )
    calls = []

    def fake(plan, task, arm, d, timeout, broker):
        calls.append(d.name)
        ok = int(task["id"]) < wins and arm == "new"
        return dict(
            passed=ok,
            status="pass" if ok else "fail",
            tokens=53,
            observed_tokens=53,
            seconds=0.01,
            over_reference=False,
            clarifications=0,
            calls=1,
            handoff="answered",
        )

    def records(plan, root):
        out = []
        for slot in plan["schedule"]:
            path = root / "trials" / slot["key"] / "result.json"
            out.append(campaign.read(path) if path.is_file() else dict(slot, status="unrun"))
        return out

    monkeypatch.setattr(run, "audited", records)
    monkeypatch.setattr(run, "audit", lambda plan, root: None)
    monkeypatch.setattr(run, "job", lambda t: t)
    monkeypatch.setattr(cli_study, "trial", fake)
    monkeypatch.setattr(cli_study, "send", lambda obj: None)
    run.run(p, tmp_path, None)
    assert len(calls) == len(set(calls)) == 2 * 16 * expected
    assert campaign.read(tmp_path / f"look-{expected}.json")["decision"]["signal"] == outcome
    summary = paired_summary(p, records(p, tmp_path)[: len(calls)])
    assert summary["new"]["assigned"] == 16 * expected
    with pytest.raises(FileExistsError):
        run.run(p, tmp_path, None)


def test_driver_only_launches_pinned_arms():
    commands = recipe("operator", Path("/tmp/snap"), "precision", 997, 4)
    assert len(commands) == 7
    assert "paired_preflight" in commands[0][-1]
    assert "paired_diagnostics" in commands[-2][-1]
    assert "paired_page" in commands[-1][-1]
    commands = commands[1:-2]
    assert "qualify" in commands[0][-1]
    assert "probe" in commands[1][-1] and "precision" in commands[1][-1]
    assert "run" in commands[2][-1] and "--proposals 4" in commands[2][-1]
    assert "paired_results" in commands[-1][-1]
    for bad in ("-F", "-oPort=17"):
        with pytest.raises(ValueError):
            recipe(bad, Path("/tmp/snap"))


def test_controller_does_not_forward_untrusted_host_instructions(tmp_path, monkeypatch):
    from luna import cli_host

    req = {"files": {"../hidden/file.cpp": "copy"}, "mode": "codebox", "prompt": "read"}
    with pytest.raises(ValueError):
        cli_host.invoke(req, "unused", None, None)


def test_report_pipeline_replays_and_displays_the_same_slots(tmp_path):
    import json
    import paired_diagnostics
    import paired_page
    from eval_suite import campaign
    tasks=[dict(id="case",family="case",area="audio",prompt="Write <header>",project="Studio")]
    rows=[]
    for i in range(3):
        for arm in ("old","new"):
            key=f"case.{i}.{arm}"
            d=tmp_path/"trials"/key
            d.mkdir(parents=True)
            (d/"trace.jsonl").write_text("{}\n")
            usage=dict(provider_prompt_tokens=15,provider_completion_tokens=5,cached_input=0)
            (d/"usage.jsonl").write_text(json.dumps(usage)+"\n")
            campaign.write(d/"cli-0.json",dict(catalog=["write"]))
            (d/"verifier.log").write_text("example completed\ncheck completed\n")
            rows.append(dict(key=key,arm=arm,block=i,task="case",status="pass",passed=True,
                             seconds=10,tokens=20,observed_tokens=20,handoff="answered",
                             calls=1,over_reference=False,clarifications=0))
    plan={"tasks":tasks}
    summary=paired_diagnostics.derive(tmp_path,plan,rows)
    assert summary["new"]["blocks"]==[1,1,1]
    for _ in range(2):
        campaign.lock(tmp_path/"diagnostics.json",{"3":summary})
    campaign.write(tmp_path/"paired.json",plan)
    campaign.write(tmp_path/"paired-ledger.json",rows)
    campaign.write(tmp_path/"look-3.json",dict(records=campaign.fingerprint(rows)))
    decision=rule.assess(tasks,rows)
    campaign.write(tmp_path/"summary.json",dict(digest=campaign.fingerprint(plan),execution={"reasons":[]},
                   stages={"3":{"decision":decision}}))
    for name in ("standard","precision"):
        for seed in (20261227,20261228):
            campaign.write(tmp_path/f"{name}-{seed}.json",dict(looks=rule.STANDARD,
                           records=[dict(gain={"rate":.03})]*5))
    html=paired_page.build(tmp_path,tmp_path)
    assert html.count('<span class="pass">')==6 and "&lt;header&gt;" in html
