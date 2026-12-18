"""Verify pipeline decisions, data display and sensitivity when repeats disagree."""
import pytest

from eval_suite import campaign
from build_luna_panel import build
from luna import protocol,report
from luna_summary import analyze
from luna_report import build as render
from drive_luna import steps


def test_schedule_retains_all_tasks_and_escapes_html(tmp_path):
    panel=tmp_path/"tasks"
    tasks=build(panel)
    for t in tasks:
        t.update(split="evolve",prompt='</p><script>bad()</script>')
    plan=dict(tasks=tasks,schedule=protocol.schedule(tasks,23),seed=23)
    rows=[]
    for i,slot in enumerate(plan["schedule"]):
        status="pass" if slot["arm"]=="A" or slot["block"]==0 else "fail"
        rows.append(dict(slot,status=status,passed=status=="pass",tokens=15,
                         observed_tokens=15,seconds=10,handoff="answered",over_reference=False))
    result=report.summarize(plan,rows,[])
    metrics=analyze(plan,rows)
    assert metrics["plain"]["discordance"]==pytest.approx(2/3)
    assert metrics["CodeBox"]["discordance"]==pytest.approx(8/15)
    assert metrics["gap"]==pytest.approx(result["workflow"]["delta"])
    campaign.write(tmp_path/"cli-plan.json",plan)
    campaign.write(tmp_path/"ledger.json",rows)
    campaign.write(tmp_path/"baseline.json",dict(result,plan=campaign.fingerprint(plan)))
    page=render(tmp_path,None)
    assert page.count("<details ")==48 and "<script>bad()" not in page
    assert page.count('class="trials"')==96
    with pytest.raises(ValueError):
        analyze(plan,rows[:-1])


def test_drive_never_rescores_a_continuation():
    commands=steps("/study/one","host")
    assert [x[0] for x in commands]==["prepare","probe","run","analyze","compare","decide"]
    assert steps("/study/one","host","compare","measured")[0][0]=="compare"
    with pytest.raises(ValueError):
        steps("/study/one","host","run","measured")
