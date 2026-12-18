"""Check intervention evidence and explain the RRSI decision without starting unqualified search."""
from pathlib import Path
import argparse
from eval_suite import campaign,calibration,workers
from luna_change import summarize,REVIEW,schedule
from advance_luna import evidence


def decision(root,analysis,change):
    plan,baseline=evidence(root)
    state=campaign.read(analysis/"progress.json")
    if state["plan"]!=campaign.fingerprint(plan) or state["baseline_complete"]!=baseline["complete"]:
        raise ValueError("baseline mismatch")
    experiment=campaign.read(change/"experiment.json")
    if (experiment["change"]!=REVIEW or experiment["code"]!=workers.digest(Path(__file__).with_name("luna_change.py"))
        or experiment["schedule"]!=schedule(experiment["tasks"],experiment["repeats"],experiment["seed"])
        or any(plan[k]!=experiment[k] for k in ("image","model","binary","cli","controller","luna"))):
        raise ValueError("experiment mismatch")
    earlier=campaign.read(change/"decision.json")
    replay=summarize(experiment,change,earlier["complete"])
    if replay!=earlier:
        raise ValueError("intervention audit changed")
    blockers=list(state["blockers"])+replay["reasons"]
    if not baseline["complete"] and experiment["repeats"]!=1:
        raise ValueError("incomplete baseline permits diagnostic comparison only")
    if not all(calibration.controls().values()):
        raise ValueError("production controls failed")
    # Recompute structural and observed criteria independently. The CLI
    # study measures the transport, while rrsi_loop accepts compiled candidates.
    preflight=calibration.preflight(experiment)
    if preflight!=campaign.read(change/"preflight.json"):
        raise ValueError("preflight changed")
    for failure in preflight["reasons"]:
        if failure not in blockers:
            blockers.append(failure)
    if not any(t["split"]=="val" for t in experiment["tasks"]):
        blockers.append("no independent validation families in this development comparison")
    for arm in experiment["arms"].values():
        if workers.digest(Path(arm["binary"]))!=arm["sha256"]:
            raise ValueError("binary drift")
    source_eligible=campaign.arm_signature(experiment["arms"]["probe"])!=campaign.arm_signature(experiment["arms"]["baseline"])
    if not source_eligible:
        blockers.append("adapter instruction comparison supplies no compiled candidate for Rust search")
    verdict=dict(baseline=state["plan"],change=earlier["recipe"],
                 keep_incumbent=bool(blockers),preflight=preflight,eligible_for_calibration=not blockers,
                 search_started=False,blockers=blockers)
    campaign.lock(analysis/"search-decision.json",verdict)
    return verdict


if __name__=="__main__":
    ap=argparse.ArgumentParser(description=__doc__)
    for k in ("root","analysis","change"):
        ap.add_argument(k,type=Path)
    print(decision(**vars(ap.parse_args())))
