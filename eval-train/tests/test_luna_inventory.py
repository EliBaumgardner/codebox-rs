"""The final development inventory preserves costs and exceptional families."""
import pytest
from build_luna_panel import build
from luna import protocol
from luna_inventory import eligible,full_statistics


def test_exception_excludes_the_whole_family_without_affecting_originals(tmp_path):
    tasks=build(tmp_path/"new")
    schedule=protocol.schedule(tasks,17)
    plan={"tasks":tasks,"schedule":schedule}
    rows=[dict(s, status="pass",tokens=12,observed_tokens=12,calls=1,passed=True,seconds=2,
               handoff="answered") for s in schedule]
    names=[tasks[i]["id"] for i in range(3)]
    for task,status in zip(names,("invalid","timeout","fail")):
        row=next(r for r in rows if r["task"]==task and r["arm"]=="A")
        row.update(status=status,passed=False)
        if status=="timeout":
            row["tokens"]=None
        if status=="fail":
            row["original_status"]="invalid"
    excluded,section,sliced=eligible(plan,rows)
    assert set(excluded)==set(names)
    assert len(section["schedule"])==len(sliced)==45*9
    assert {r["task"] for r in sliced}.isdisjoint(names)
    full=full_statistics(rows)
    assert full["workflows"]["CodeBox"]["unknown_costs"]==1
    assert full["workflows"]["CodeBox"]["tokens_per_pass"] is None
    assert full["unchanged"]["disagreements"]==3
    assert full["gap"]==pytest.approx(-3/288)
    rows[0]["status"]="unrun"
    with pytest.raises(ValueError):
        eligible(plan,rows)
