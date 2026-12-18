"""Build a distinct development extension only for a complete, valid timing block.

Do not overwrite the stopped protocol. Preserve all matched observations and
every original arm, block, seed, deadline and command. Change scheduling only.
"""
import concurrent.futures as cf
import fcntl
from pathlib import Path
import shutil
from statistics import mean
import sys
import threading
import time

from advance_luna import evidence
from eval_suite import campaign, workers
from luna import cli_study, report


def timing(plan,first,elapsed):
    if len(first)!=36 or not all(r["status"] in report.GRADES for r in first):
        raise ValueError("incomplete timing block")
    if any(any(r[k]!=v for k,v in slot.items()) for slot,r in zip(plan["schedule"],first)):
        raise ValueError("order changed")
    triples=[sum(r["seconds"] for r in first[i:i+3]) for i in range(0,36,3)]
    jobs=plan["jobs"]
    work=mean(triples)*(len(plan["schedule"])-36)/3
    # List scheduling on each of three sequential blocks, assuming the
    # observed maximum and mean persist. This is a projection, not a guarantee.
    return elapsed+work/jobs+3*(1-1/jobs)*max(triples)


def start(root,dest,broker):
    plan,old=evidence(root)
    if old["stops"]!=["projected runtime exceeds ceiling"] or broker.info!=plan["cli"]:
        raise ValueError("only unchanged timing-limited study may extend")
    history=campaign.read(root/"ledger.json")
    if any(r["status"]!="unrun" for r in history[36:]):
        raise ValueError("never reassign attempted work")
    elapsed=campaign.read(root/"execution.json")["seconds"]
    projected=timing(plan,history[:36],elapsed)
    if projected>plan["wall_seconds"]:
        raise ValueError("work estimate exceeds the fixed wall limit")
    dest.mkdir(mode=0o700)
    with (dest/"controller.lock").open("a") as guard:
        fcntl.flock(guard,fcntl.LOCK_EX|fcntl.LOCK_NB)
        for src in ("plan.json","qualification.json","cli-plan.json","cli-probe.json"):
            shutil.copy2(root/src,dest/src)
        for src in ("controls","cli-probe","trials"):
            shutil.copytree(root/src,dest/src)
        amendment=dict(source=str(root.resolve()),prior_receipt=campaign.fingerprint(history),
                       prior_elapsed=elapsed,projection_seconds=projected,
                       scheduler=workers.digest(Path(__file__)),total_budget=plan["wall_seconds"],
                       unchanged_first_slots=36,complete_slots_without_retries=True)
        campaign.write(dest/"extension.json",amendment)
        tasks={t["id"]:t for t in plan["tasks"]}
        stop=threading.Event()
        start=time.monotonic()
        reasons=[]
        cli_study.send(dict(progress=amendment))
        def halt(reason):
            if reason not in reasons:
                reasons.append(reason)
            stop.set()
        def triple(group):
            for slot in group:
                if stop.is_set():
                    return
                if elapsed+time.monotonic()-start+plan["timeout"]>plan["wall_seconds"]:
                    halt("insufficient time remaining")
                    return
                d=dest/"trials"/slot["key"]
                d.mkdir()
                campaign.write(d/"reservation.json",slot)
                result=cli_study.trial(plan,tasks[slot["task"]],slot["arm"],d,plan["timeout"],broker)
                campaign.write(d/"result.json",dict(**slot,**result))
                campaign.write(d/"receipt.json",report.evidence_hash(d))
                if result["status"] not in report.GRADES or result["tokens"] is None:
                    halt("unusable or incomplete evidence")
        with cf.ThreadPoolExecutor(plan["jobs"]) as pool:
            for lo,hi in ((36,144),(144,288),(288,432)):
                if stop.is_set():
                    break
                list(pool.map(triple,[plan["schedule"][i:i+3] for i in range(lo,hi,3)]))
                rows=report.ledger(plan,dest)
                if rows[:36]!=history[:36]:
                    halt("historical data changed")
                if stop.is_set():
                    break
                if any(r["status"] not in report.GRADES for r in rows[:hi]):
                    halt("evidence audit failed")
                jobs=[r for r in rows[lo:hi] if r["arm"]!="B"]
                if not any(r["status"] in ("pass","fail") for r in jobs):
                    halt("no deliveries")
                cli_study.send(dict(progress=f"{hi} scheduled slots audited"))
        total=elapsed+time.monotonic()-start
        if total>plan["wall_seconds"]:
            halt("wall time exceeded")
        campaign.write(dest/"execution.json",dict(reasons=reasons,seconds=total,projection_seconds=projected))
        rows=report.ledger(plan,dest)
        summary=report.summarize(plan,rows,reasons)
        campaign.write(dest/"ledger.json",rows)
        campaign.write(dest/"baseline.json",dict(summary,plan=campaign.fingerprint(plan)))
        cli_study.send(dict(progress=dict(complete=summary["complete"],stops=reasons,groups=summary["groups"])))


if __name__=="__main__":
    start(Path(sys.argv[1]),Path(sys.argv[2]),cli_study.Broker())
