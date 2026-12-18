"""Complete the observation of a preassigned control, with no eligibility credit.

A single reference-limit overrun by the candidate disqualifies its original
comparison. The untouched control is only for a matched cost and grade report.
"""
from pathlib import Path
import json
from eval_suite import campaign,workers
from luna import cli_study,report
from luna_change import Proposal

source=Path("change")
out=Path("diagnostic")


def main(broker):
    plan=campaign.read(source/"experiment.json")
    if plan["cli"]!=broker.info or plan["repeats"]!=1:
        raise ValueError("require the same diagnostic")
    queue=plan["schedule"]
    remaining=[s for s in queue if not (source/"trials"/s["key"]).exists()]
    if len(remaining)!=1 or remaining[0]["arm"]!="baseline":
        raise ValueError("require exactly one previously unassigned baseline")
    slot=remaining[0]
    task=next(t for t in plan["tasks"] if t["id"]==slot["task"])
    out.mkdir(mode=0o700)
    dest=out/"trials"/slot["key"]
    dest.mkdir(parents=True)
    campaign.write(dest/"reservation.json",slot)
    result=cli_study.trial(plan,task,slot["arm"],dest,plan["timeout"],Proposal(broker,dest,False))
    campaign.write(dest/"result.json",dict(**slot,**result))
    campaign.write(dest/"receipt.json",report.evidence_hash(dest))
    # Only reconstruct descriptive counts. Retain the original budget veto.
    rows=[]
    seen=set()
    tasks={t["id"]:t for t in plan["tasks"]}
    for s in queue:
        d=(out if s==slot else source)/"trials"/s["key"]
        if report.evidence_hash(d)!=campaign.read(d/"receipt.json"):
            raise ValueError("changed evidence")
        row=report._audit(dict(plan,token_cap=None),tasks[s["task"]],s,d,seen)
        raw=[json.loads(line) for line in (d/"exposure.jsonl").read_text().splitlines()]
        if len(raw)!=row["calls"] or any(v["exposed"]!=(s["arm"]=="probe") for v in raw):
            raise ValueError("exposure mismatch")
        rows.append(row)
    campaign.write(out/"ledger.json",rows)
    details=dict(eligible=False,post_stop=slot["key"],over_limit=[
        r["key"] for r in rows if r["observed_tokens"]>plan["token_cap"]])
    for scope in ("evolve","retention"):
        details[scope]={a:report.counts([r for r in rows if r["arm"]==a and tasks[r["task"]]["split"]==scope])
                        for a in plan["arms"]}
    campaign.write(out/"comparison.json",details)
    cli_study.send(dict(progress=details))


if __name__=="__main__":
    main(cli_study.Broker())
