"""The intervention has an unchanged comparison and cannot authorize search."""
import json
import pytest
from eval_suite import campaign,calibration
from build_luna_panel import build
from luna_change import select,schedule,Proposal,REVIEW,ARMS


def test_only_new_cases_and_protected_work(tmp_path):
    folder=tmp_path/"study"
    tasks=campaign.load_tasks(folder,build(folder))
    cases=select({"tasks":tasks},tmp_path/"old")
    assert len(cases)==14
    assert sum(c["protected"] for c in cases)==2
    assert len({c["family"] for c in cases})==14
    order=schedule(cases,3,82)
    assert len(order)==len({k["key"] for k in order})==126
    assert schedule(cases[::-1],3,82)==order
    for c in cases:
        for a in ARMS:
            assert {i%3 for i,s in enumerate(order) if s["task"]==c["id"] and s["arm"]==a}=={0,1,2}
    check=calibration.preflight(dict(tasks=cases,repeats=1,objective="quality",alpha=.05,arms=ARMS))
    assert "need at least three attempts per task" in check["reasons"]


def test_change_is_general_and_metered(tmp_path):
    class Stub:
        def call(self,data,timeout,check):
            return data
    original={"mode":"codebox","prompt":"action","files":{"x.cpp":"test"}}
    proposal=Proposal(Stub(),tmp_path,True)
    with pytest.raises(ValueError):
        proposal.call(original,4,None)
    changed=dict(original,prompt="action"+REVIEW)
    assert proposal.call(changed,4,None)==changed
    assert original["prompt"]=="action"
    assert json.loads((tmp_path/"exposure.jsonl").read_text())==dict(
        change=campaign.fingerprint(REVIEW),request=campaign.fingerprint(changed),exposed=True)
    with pytest.raises(ValueError):
        proposal.call(dict(changed,mode="plain"),4,None)
