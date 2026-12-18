"""Test one general change to the CodeBox action prompt under matched CLI conditions.

This separate controller consumes a completed development report. It cannot
write the production readiness receipt or alter the production harness.
"""
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
from random import Random
import threading

from build_luna_panel import build
from check_luna_panel import qualify
from eval_suite import calibration, campaign, workers
from luna import cli_study, report
from advance_luna import evidence

# A single general change motivated by premature completion after a public pass.
REVIEW = (
    "\nVerification policy for this work order: before proposing the patch, check it against "
    "each stated requirement, including interactions between requirements. Choose an edge case "
    "the visible example does not cover and check the proposed implementation against it. "
    "If the implementation falls short, correct the patch before returning the operations. "
    "Do not claim that a test ran unless the worker returned its result."
)
ARMS=("baseline","control","probe")
PROTECTED=("pitch_anchor","palette_import")


class Proposal:
    """Verify exposure to the compiled intervention on every model step."""
    def __init__(self,broker,destination,expected):
        self.broker=broker
        self.destination=destination
        self.expected=expected

    def call(self,req,timeout,check):
        if req["mode"]!="codebox" or (REVIEW.strip() in req["prompt"])!=self.expected:
            raise ValueError("intervention exposure mismatch")
        with (self.destination/"exposure.jsonl").open("a") as f:
            print(json.dumps(dict(request=campaign.fingerprint(req),exposed=self.expected,
                                  change=campaign.fingerprint(REVIEW))),file=f)
        return self.broker.call(req,timeout,check)


def select(plan, root):
    # Include every replacement, not just those with low observed scores.
    ids={p.stem for p in Path("luna_extension").glob("*.case")}
    dev=[t for t in plan["tasks"] if t["id"] in ids]
    if len(dev)!=12 or len({t["family"] for t in dev})!=12:
        raise ValueError("expected twelve distinct replacement cases")
    original=build(root,original=True)
    selected=[s for s in original if s["id"] in PROTECTED]
    retention=campaign.load_tasks(root,selected)
    if len(retention)!=len(PROTECTED):
        raise ValueError("missing protected family")
    for task,spec in zip(retention,selected,strict=True):
        task.update(editable=spec["editable"],area=spec["area"],project=spec["project"],
                    split="retention",protected=True)
    return dev+retention


def schedule(tasks,repeats,seed):
    rng=Random(seed)
    names=sorted(t["id"] for t in tasks)
    orders={n:rng.sample(ARMS,3) for n in names}
    rows=[]
    for rep in range(repeats):
        rng.shuffle(names)
        for name in names:
            order=orders[name]
            rows.extend(dict(task=name,arm=a,block=rep,key=f"{name}.{rep}.{a}")
                        for a in order[rep:]+order[:rep])
    return rows


def summarize(plan,root,complete):
    data=report.ledger(plan,root)
    campaign.write(root/"ledger.json",data)
    clean=complete and all(r["status"] in report.GRADES and r["tokens"] is not None for r in data)
    for row in data:
        if row["status"] in report.GRADES:
            lines=(root/"trials"/row["key"]/"exposure.jsonl").read_text().splitlines()
            usage=(root/"trials"/row["key"]/"usage.jsonl").read_text().splitlines()
            if len(lines)!=row["calls"] or len(lines)!=len(usage):
                clean=False
            for line,rec in zip(lines,usage):
                item=json.loads(line)
                if (item["change"]!=campaign.fingerprint(plan["change"]) or
                    item["request"]!=json.loads(rec)["request_digest"] or item["exposed"]!=(row["arm"]=="probe")):
                    clean=False
    result=dict(complete=clean,recipe=campaign.fingerprint(plan),search_authorized=False,
                counts={a:report.counts([r for r in data if r["arm"]==a]) for a in ARMS})
    if clean:
        for split in ("evolve","retention"):
            names={t["id"] for t in plan["tasks"] if t["split"]==split}
            result[split]={a:report.counts([r for r in data if r["task"] in names and r["arm"]==a]) for a in ARMS}
        scores=campaign.report(plan,[dict(r,repeat=r["block"]) for r in data])
        reasons,signal=calibration.assess(plan,dict(unknown_spend=False,comparisons=scores))
        result.update(reasons=reasons,signal=signal)
        campaign.write(root/"matched.json",scores)
    else:
        result["reasons"]=["incomplete or invalid evidence"]
    campaign.write(root/"decision.json",result)
    return result


def study(baseline,state,out,broker):
    plan,result=evidence(baseline)
    progress=campaign.read(state/"progress.json")
    if progress["plan"]!=campaign.fingerprint(plan) or broker.info!=plan["cli"]:
        raise ValueError("wrong baseline or host")
    diagnostic = not result["complete"]
    if diagnostic:
        # Incomplete costs cannot support a calibration. A separate one-shot
        # diagnostic still tests the proposed mechanism on all twelve cases.
        from luna_inventory import eligible
        prior=campaign.read(baseline/"ledger.json")
        excluded,section,subset=eligible(plan,prior)
        reviewed=campaign.read(state/"inventory.json")
        result=report.summarize(section,subset,[])
        if reviewed["scored"]!=result or reviewed["excluded"]!=excluded:
            raise ValueError("subset changed")
    elif not progress["baseline_complete"]:
        raise ValueError("baseline not released")
    if not result["all_six"] or len(result["repeated_wrong_for_review"])<2:
        raise ValueError("no stable strengths or recurring errors")
    out.mkdir(mode=0o700)
    original=out.resolve()/"protected_source"
    tasks=select(plan,original)
    controls=out/"controls"
    controls.mkdir()
    for t in tasks:
        if t["protected"] and not qualify(original,t,controls,image=plan["image"])["qualified"]:
            raise ValueError("retention control failed")
    # Inadequate sensitivity limits this to one mechanism check on each
    # family, with both unchanged copies. No repeated search on weak evidence.
    powered=all(progress["forecasts"][str(s)]["current_screen"] is not None for s in (20261217,20261218))
    reps=3 if not diagnostic and powered and result["optimistic_sign_only"]["attainable"] else 1
    seed=20261218
    binaries={k:plan["binary"] for k in ARMS}
    binaries["probe"]=campaign._arm(Path.cwd(),dict(binary="review-rig"))
    if binaries["probe"]["sha256"]==binaries["baseline"]["sha256"]:
        raise ValueError("identical candidate")
    config=dict(plan,tasks=tasks,arms=binaries,repeats=reps,
                change=REVIEW,objective="quality",token_cap=200000,alpha=.05,
                code=workers.digest(Path(__file__)),schedule=schedule(tasks,reps,seed),seed=seed,
                scope="manual intervention diagnostic",max_trials=3*reps*len(tasks),
                rationale="full comparison" if reps==3 else "diagnostic only, no calibration credit")
    campaign.write(out/"experiment.json",config)
    campaign.write(out/"preflight.json",calibration.preflight(config))
    root=out/"trials"
    root.mkdir()
    stop=threading.Event()
    by_name={t["id"]:t for t in tasks}
    def triple(slots):
        for slot in slots:
            if stop.is_set():return
            d=root/slot["key"];d.mkdir()
            campaign.write(d/"reservation.json",slot)
            b=Proposal(broker,d,slot["arm"]=="probe")
            r=cli_study.trial(dict(config,binary=binaries[slot["arm"]]),by_name[slot["task"]],slot["arm"],d,config["timeout"],b)
            campaign.write(d/"result.json",dict(**slot,**r))
            campaign.write(d/"receipt.json",report.evidence_hash(d))
            if r["status"] not in report.GRADES or r["tokens"] is None or r["tokens"]>config["token_cap"]:
                stop.set()
    with ThreadPoolExecutor(plan["jobs"]) as pool:
        for rep in range(reps):
            subset=[s for s in config["schedule"] if s["block"]==rep]
            list(pool.map(triple,[subset[i:i+3] for i in range(0,len(subset),3)]))
    outcome=summarize(config,out,not stop.is_set())
    cli_study.send(dict(progress=outcome))


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ("baseline","state","out"):
        parser.add_argument(name,type=Path)
    args=parser.parse_args()
    study(args.baseline,args.state,args.out,cli_study.Broker())
