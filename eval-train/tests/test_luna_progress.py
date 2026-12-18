import pytest

from advance_luna import summarize
from build_luna_panel import build
from continue_luna import timing
from luna import protocol


def test_time_projection_uses_work_with_one_tail_per_remaining_block(tmp_path):
    tasks=build(tmp_path/"panel")
    slots=protocol.schedule(tasks,20261217)
    rows=[dict(**s,seconds=90 if i<3 else 30,status="pass") for i,s in enumerate(slots[:36])]
    plan=dict(jobs=12,schedule=slots)
    # 132 triples remain, mean group time 105 seconds, max 270 seconds.
    assert timing(plan,rows,270)==pytest.approx(270+132*105/12+3*11*270/12)
    rows[0]["status"]="timeout"
    with pytest.raises(ValueError):
        timing(plan,rows,270)
    with pytest.raises(ValueError):
        timing(plan,rows[1:],270)
    rows[0]["status"]="pass"
    with pytest.raises(ValueError):
        timing(plan,list(reversed(rows)),270)


def test_missing_delivery_is_not_evidence_of_sensitivity():
    assert summarize(dict(complete=False))
    r=dict(complete=True,all_six=["a"],repeated_wrong_for_review=[],
           optimistic_sign_only=dict(attainable=True))
    assert summarize(r)
    r["repeated_wrong_for_review"]=["x","y"]
    assert not summarize(r)
    r["optimistic_sign_only"]["attainable"]=False
    assert summarize(r)
