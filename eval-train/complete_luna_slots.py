"""Finish still-unassigned work after confirmed solver and submitted-code timeouts.

Preserve every original status. This is a development inventory. It cannot
issue an inference, readiness or promotion decision from incomplete evidence.
"""
import fcntl
import shutil
import time
import sys
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
from eval_suite import campaign, workers
from advance_luna import evidence
from luna import cli_study,report


def main(source,out,broker):
    plan,summary=evidence(source)
    history=campaign.read(source/"ledger.json")
    if plan["cli"]!=broker.info or summary["complete"]:
        raise ValueError("wrong configuration")
    keys={r["key"] for r in history if r["status"]!="unrun"}
    if any(r["status"]=="interrupted" or r.get("reason")=="audit" for r in history):
        raise ValueError("evidence must be intact")
    time_used=campaign.read(source/"execution.json")["seconds"]
    out.mkdir(mode=0o700)
    with (out/"controller.lock").open("a") as guard:
        fcntl.flock(guard,fcntl.LOCK_EX|fcntl.LOCK_NB)
        for item in ("controls","cli-probe","trials"):
            shutil.copytree(source/item,out/item)
        for item in ("plan.json","cli-plan.json","cli-probe.json","qualification.json"):
            shutil.copy2(source/item,out/item)
        if report.ledger(plan,out)!=history:
            raise ValueError("prior records changed")
        tasks={t["id"]:t for t in plan["tasks"]}
        campaign.write(out/"inventory.json",dict(parent=str(source.resolve()),previous_slots=len(keys),
                       ledger=campaign.fingerprint(history),script=workers.digest(Path(__file__))))
        start=time.monotonic()
        def fill(group):
            for slot in group:
                if slot["key"] in keys:continue
                if time_used+time.monotonic()-start+plan["timeout"]>plan["wall_seconds"]:
                    return
                d=out/"trials"/slot["key"]
                d.mkdir()
                campaign.write(d/"reservation.json",slot)
                r=cli_study.trial(plan,tasks[slot["task"]],slot["arm"],d,plan["timeout"],broker)
                campaign.write(d/"result.json",dict(**slot,**r))
                campaign.write(d/"receipt.json",report.evidence_hash(d))
                if r["status"]=="invalid" and r["reason"]:
                    raise ValueError("controller or provider failed, preserve evidence")
        queue=plan["schedule"]
        with ThreadPoolExecutor(plan["jobs"]) as pool:
            list(pool.map(fill,[queue[i:i+3] for i in range(0,len(queue),3)]))
        total=time_used+time.monotonic()-start
        rows=report.ledger(plan,out)
        for old,new in zip(history,rows,strict=True):
            if old["key"] in keys and old!=new:
                raise ValueError("prior observation changed")
        reasons=["original solver deadline or unresolved grade retained"]
        if total>plan["wall_seconds"]:reasons.append("wall time exceeded")
        campaign.write(out/"execution.json",dict(seconds=total,reasons=reasons))
        campaign.write(out/"ledger.json",rows)
        campaign.write(out/"baseline.json",dict(report.summarize(plan,rows,reasons),plan=campaign.fingerprint(plan)))
        cli_study.send(dict(progress=dict(attempts=sum(r["status"]!="unrun" for r in rows),elapsed=total)))


if __name__=="__main__":
    main(Path(sys.argv[1]),Path(sys.argv[2]),cli_study.Broker())
