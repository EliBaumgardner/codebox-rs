"""Report all original slots, with a separate complete-family development sensitivity analysis."""
from collections import Counter
import argparse
from statistics import mean
from pathlib import Path
from eval_suite import campaign
from advance_luna import evidence, families
from luna import report,sensitivity
from luna_summary import analyze


def eligible(plan,rows):
    if len(rows)!=len(plan["schedule"]) or any(
        r["status"] in ("unrun","interrupted") for r in rows):
        raise ValueError("unfinished inventory")
    excluded=sorted({r["task"] for r in rows if r["status"] not in report.GRADES or r["tokens"] is None or r.get("original_status")})
    subset=[r for r in rows if r["task"] not in excluded]
    section=dict(plan,tasks=[t for t in plan["tasks"] if t["id"] not in excluded],
                 schedule=[s for s in plan["schedule"] if s["task"] not in excluded])
    if len(section["tasks"])<2 or {t["area"] for t in section["tasks"]}!=set(report.AREAS):
        raise ValueError("insufficient complete areas")
    return excluded,section,subset


def full_statistics(rows):
    summary={}
    primary={}
    for name,arms in (("CodeBox",["A","A2"]),("plain",["B"])):
        group=[r for r in rows if r["arm"] in arms]
        summary[name]=report.counts(group)
        summary[name]["above_reference"]=sum(r.get("over_reference",False) for r in group)
        primary[name]=summary[name]["verified_per_assignment"]
        summary[name]["blocks"]=[dict(Counter(r["status"] for r in group if r["block"]==i)) for i in range(3)]
        summary[name]["calls"]=sum(r["calls"] for r in group)
    by_key={(r["task"],r["block"],r["arm"]):r for r in rows}
    pairs=[(r,by_key[r["task"],r["block"],"A2"]) for r in rows if r["arm"]=="A"]
    diffs=[int(x["passed"])-int(y["passed"]) for x,y in pairs]
    joint=Counter("|".join([a["status"],b["status"]]) for a,b in pairs)
    return dict(workflows=summary,gap=primary["CodeBox"]-primary["plain"],
                unchanged=dict(joint=joint,delta=mean(diffs),disagreements=sum(map(abs,diffs)),
                conditional95=report.unchanged(diffs)))


def measure(source,out):
    plan,base=evidence(source)
    rows=campaign.read(source/"ledger.json")
    excluded,section,subset=eligible(plan,rows)
    out.mkdir(exist_ok=True)
    scored=report.summarize(section,subset,[])
    if not scored["complete"]:
        raise ValueError("incomplete matched subset")
    result=dict(plan=campaign.fingerprint(plan),excluded=excluded,all_slots=full_statistics(rows),
                complete_families=len(section["tasks"]),eligible_metrics=analyze(section,subset),
                by_area=families(scored),scored=scored,full_evidence_complete=base["complete"],
                interpretation="All slots count verified delivery by the deadline. Conditional estimates use complete families only. No promotion.")
    campaign.lock(out/"inventory.json",result)
    print(result["all_slots"],flush=True)
    progress=dict(plan=result["plan"],baseline_complete=base["complete"],
                  complete_families=result["complete_families"],forecasts={},search_authorized=False,
                  blockers=["Full panel has disputed grades or incomplete cost. Complete-family results are diagnostic only."])
    for seed,settings in [(20261217,{}),(20261218,{}),(20261219,dict(invalid=.001,drift=.03)),
                          (20261220,dict(protected=.8)),(20261221,dict(proposals=3))]:
        model=sensitivity.forecast(scored,seed=seed,worlds=2000,**settings)
        campaign.lock(out/f"design-{seed}.json",model)
        progress["forecasts"][str(seed)]=model["minimum_tested_gain_at_80_power_5_false_alarm"]
    if any(progress["forecasts"][str(s)]["current_screen"] is None for s in (20261217,20261218)):
        progress["blockers"].append("no broad gain met the planning bounds for the full decision rule")
    campaign.lock(out/"progress.json",progress)
    print(progress)


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("root",type=Path)
    p.add_argument("out",type=Path)
    args=p.parse_args()
    measure(args.root,args.out)
