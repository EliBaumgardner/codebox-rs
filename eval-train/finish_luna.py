"""Continue only untouched CLI slots after an independently reproduced race.

Use an append-only adjudication record. A valid counterexample to a required
invariant is a failed submission. Preserve the original verdict and both logs.
No unknown spend, bad environment or interrupted trial may be reclassified.
"""
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import fcntl
import shutil
import sys
import threading
import time
from advance_luna import evidence
from eval_suite import campaign,workers
from luna import report,cli_study


def proof(root,row):
    folder=root/"trials"/row["key"]
    if (row["status"]!="invalid" or row.get("reason") is not None or not row["edits"]
        or not row["tokens"] or row["task"]!="state_copy"):
        raise ValueError("not a confirmed nondeterministic submission")
    logs=[(folder/name).read_text() for name in ("verifier.log","regrade.log")]
    if (not any("check.cpp:21 failed: v.x == -v.y && v.tempo == 99" in s for s in logs)
        or not any("check completed" in s for s in logs)):
        raise ValueError("not an observed torn save")
    if row["key"]!="state_copy.0.B":
        raise ValueError("need separate submission review")
    stats={}
    for variant in ("delivered","reference","alternate"):
        lines=Path("concurrency-audit",variant+".log").read_text().splitlines()
        bad=lines.count("mismatch")
        if bad+lines.count("check completed")!=80 or (
            (variant=="delivered" and bad==0) or (variant!="delivered" and bad)):
            raise ValueError("inconclusive reproduction")
        stats[variant]=bad
    return dict(key=row["key"],prior=row,sha256=workers.digest(folder/"submission/state_copy.hpp"),
                assertion="check.cpp:21",mismatches_in_80=stats,decision="fail")


def amend(root,dest,row):
    record=proof(root,row)
    folder=dest/"trials"/row["key"]
    if report.evidence_hash(folder)!=campaign.read(folder/"receipt.json"):
        raise ValueError("prior evidence differs")
    campaign.write(folder/"adjudication.json",record)
    campaign.write(folder/"result.json",dict(row,status="fail",original_status="invalid"))
    campaign.write(folder/"receipt.json",report.evidence_hash(folder))


def main(root,dest,broker):
    plan,outcome=evidence(root)
    if plan["cli"]!=broker.info or outcome["complete"]:
        raise ValueError("incompatible continuation")
    history=campaign.read(root/"ledger.json")
    first=[r for r in history if r["status"]!="unrun"]
    invalid=[r for r in first if r["status"] not in report.GRADES]
    if len(invalid)!=1:
        raise ValueError("unsupported case")
    record=proof(root,invalid[0])
    elapsed=campaign.read(root/"execution.json")["seconds"]
    dest.mkdir(mode=0o700)
    with (dest/"controller.lock").open("a") as guard:
        fcntl.flock(guard,fcntl.LOCK_EX|fcntl.LOCK_NB)
        for name in ("plan.json","cli-plan.json","qualification.json","cli-probe.json"):
            shutil.copy2(root/name,dest/name)
        for name in ("controls","trials","cli-probe"):
            shutil.copytree(root/name,dest/name)
        amend(root,dest,invalid[0])
        current=report.ledger(plan,dest)
        oldkeys={r["key"] for r in first}
        for new,old in zip(current,history,strict=True):
            if old["key"]==record["key"]:
                if new["status"]!="fail":
                    raise ValueError("audit failed on reproduced race")
            elif old!=new:
                raise ValueError("historical evidence changed")
        manifest=dict(source=str(root.resolve()),prior_digest=campaign.fingerprint(history),prior_elapsed=elapsed,
                      preserved=len(first),unrun=len(history)-len(first),decision=record,
                      code=workers.digest(Path(__file__)))
        campaign.write(dest/"continuation.json",manifest)
        cli_study.send(dict(progress=f"Preserved {len(first)} assignments. Continuing untouched slots."))
        tasks={t["id"]:t for t in plan["tasks"]}
        began=time.monotonic()
        stop=threading.Event()
        reasons=[]
        def halt(why):
            if why not in reasons:
                reasons.append(why)
            stop.set()
        def run(group):
            for slot in group:
                if slot["key"] in oldkeys:
                    continue
                if stop.is_set():
                    return
                if elapsed+time.monotonic()-began+plan["timeout"]>plan["wall_seconds"]:
                    halt("insufficient time for full deadline")
                    return
                d=dest/"trials"/slot["key"]
                d.mkdir()
                campaign.write(d/"reservation.json",slot)
                result=cli_study.trial(plan,tasks[slot["task"]],slot["arm"],d,plan["timeout"],broker)
                campaign.write(d/"result.json",dict(**slot,**result))
                campaign.write(d/"receipt.json",report.evidence_hash(d))
                if result["status"] not in report.GRADES or result["tokens"] is None:
                    halt("unusable or incomplete evidence")
        with ThreadPoolExecutor(plan["jobs"]) as pool:
            for start in (0,144,288):
                if stop.is_set():break
                end=start+144
                list(pool.map(run,[plan["schedule"][i:i+3] for i in range(start,end,3)]))
                rows=report.ledger(plan,dest)
                if any(r["status"] not in report.GRADES for r in rows[:end]):
                    halt("unverified or incomplete records")
                    break
                cli_study.send(dict(progress=f"{end} slots audited"))
        total=elapsed+time.monotonic()-began
        if total>plan["wall_seconds"]:
            halt("wall limit")
        campaign.write(dest/"execution.json",dict(reasons=reasons,seconds=total))
        rows=report.ledger(plan,dest)
        campaign.write(dest/"ledger.json",rows)
        result=report.summarize(plan,rows,reasons)
        campaign.write(dest/"baseline.json",dict(result,plan=campaign.fingerprint(plan)))
        cli_study.send(dict(progress=dict(complete=result["complete"],reasons=reasons)))


if __name__=="__main__":
    main(Path(sys.argv[1]),Path(sys.argv[2]),cli_study.Broker())
