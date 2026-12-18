"""Audit a CLI baseline, estimate attainable resolution and check search prerequisites."""
from __future__ import annotations
import argparse
import fcntl
from pathlib import Path

from eval_suite import campaign,calibration
from luna import cli_study,report,sensitivity,protocol
from luna.__main__ import verified_controls
from review_luna_cli import inspect


def evidence(root):
    plan=campaign.read(root/"plan.json")
    protocol.check_frozen(plan)
    verified_controls(root,plan)
    cli=campaign.read(root/"cli-plan.json")
    if cli!=cli_study.cli_plan(plan,cli["cli"]):
        raise ValueError("CLI recipe drift")
    receipt=campaign.read(root/"cli-probe.json")
    if (receipt["plan"]!=campaign.fingerprint(cli)
        or receipt["evidence"]!=report.evidence_hash(root/"cli-probe")):
        raise ValueError("probe receipt changed")
    rows=report.ledger(cli,root)
    if rows!=campaign.read(root/"ledger.json"):
        raise ValueError("ledger differs from saved evidence")
    run=campaign.read(root/"execution.json")
    result=report.summarize(cli,rows,run["reasons"])
    if dict(result,plan=campaign.fingerprint(cli))!=campaign.read(root/"baseline.json"):
        raise ValueError("non-reproducible baseline")
    return cli,result


def summarize(result):
    issues=[]
    if not result["complete"]:
        issues.append("incomplete assignments or operational stop")
    else:
        if not result["all_six"]:
            issues.append("no observed six-draw success")
        if len(result["repeated_wrong_for_review"])<2:
            issues.append("insufficient families with recurrent submitted errors")
        if not result["optimistic_sign_only"]["attainable"]:
            issues.append("a perfect candidate cannot clear signal requirement")
    return issues


def families(result):
    out={}
    for name,row in result["families"].items():
        area=row["area"]
        strata=out.setdefault(area,{"tasks":0,"pass":0,"fail":0,"missing_edit":0,"cli_pass":0})
        strata["tasks"]+=1
        for arm in ("A","A2"):
            for status in row["outcomes"][arm]:
                strata[status]+=1
        strata["cli_pass"]+=row["outcomes"]["B"].count("pass")
    return out


def advance(root,out,worlds=2000):
    with (root/"controller.lock").open("a") as lock:
        fcntl.flock(lock,fcntl.LOCK_EX|fcntl.LOCK_NB)
        plan,result=evidence(root)
        review=inspect(root)
        out.mkdir(exist_ok=True)
        campaign.lock(out/"review.json",review)
        reasons=summarize(result)
        state=dict(plan=campaign.fingerprint(plan),blockers=reasons,
                   baseline_complete=result["complete"],controls=calibration.controls(),
                   search_authorized=False)
        if result["complete"]:
            state.update(by_area=families(result),repeatability=result["identical"],
                         opportunity=result["optimistic_sign_only"],workflow=result["workflow"],
                         forecasts={})
            for seed,settings in [(20261217,{}),(20261218,{}),(20261219,dict(invalid=.001,drift=.03)),
                                  (20261220,dict(protected=.8)),(20261221,dict(proposals=3))]:
                forecast=sensitivity.forecast(result,seed=seed,worlds=worlds,**settings)
                campaign.lock(out/f"design-{seed}.json",forecast)
                state["forecasts"][str(seed)]=forecast["minimum_tested_gain_at_80_power_5_false_alarm"]
            if any(state["forecasts"][str(s)]["current_screen"] is None for s in (20261217,20261218)):
                reasons.append("no broad gain met the planning bounds for the full decision rule")
        # A planning analysis never issues the production calibration receipt.
        state["next_requirement"]="independently measured intervention, retention and fresh validation"
        campaign.lock(out/"progress.json",state)
        return state


if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("study",type=Path)
    parser.add_argument("out",type=Path)
    args=parser.parse_args()
    print(advance(args.study,args.out))
