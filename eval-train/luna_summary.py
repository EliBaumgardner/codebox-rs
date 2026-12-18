"""Audited CLI results, completion reasons and within-task variation."""
from collections import Counter
from math import sqrt,comb
from statistics import mean, NormalDist
from itertools import combinations
from pathlib import Path
import argparse
from eval_suite import campaign
from advance_luna import evidence
from luna.report import discordance


def metrics(rows):
    counts=Counter(x["status"] for x in rows)
    return dict(attempts=len(rows),statuses=dict(counts),tokens=sum(x['tokens'] for x in rows),
                prompt_returned=dict(Counter(x["handoff"] for x in rows)),
                tokens_per_pass=sum(x["tokens"] for x in rows)/counts["pass"] if counts["pass"] else None,
                success=counts["pass"]/len(rows))


def analyze(plan,rows):
    if (len(rows)!=len(plan["tasks"])*9 or
        any(r["status"] not in ("pass","fail","missing_edit") or r["tokens"] is None for r in rows)):
        raise ValueError("complete panel required")
    group={t["id"]:{"plain":[],"CodeBox":[]} for t in plan["tasks"]}
    for row in rows:
        group[row["task"]]["plain" if row["arm"]=="B" else "CodeBox"].append(row)
    output={}
    for arm,k in [("plain",3),("CodeBox",6)]:
        sets=[x[arm] for x in group.values()]
        if any(len(x)!=k for x in sets):
            raise ValueError("unbalanced")
        hist=Counter(sum(r["passed"] for r in lst) for lst in sets)
        pairs=Counter()
        for lst in sets:
            for a,b in combinations(lst,2):
                pairs["/".join(sorted([a["status"],b["status"]]))]+=1
        q=mean(discordance([r["passed"] for r in lst]) for lst in sets)
        n=len(sets)
        # Under independent repeated draws on the same families. No transfer assumption.
        diff_sd=sqrt(q/(3*n))
        allrows=[r for lst in sets for r in lst]
        output[arm]=dict(metrics(allrows),passes_per_task=dict(hist),discordance=q,unordered_pairs=dict(pairs),
            all_three=mean(comb(sum(r["passed"] for r in lst),3)/comb(len(lst),3) for lst in sets),
            single_pass_panel_sd=sqrt(q/(2*n)),three_repeat_difference_sd=diff_sd,
            approximate_one_sided_mde=(NormalDist().inv_cdf(.95)+NormalDist().inv_cdf(.8))*diff_sd,
            by_block=[metrics([r for r in allrows if r["block"]==i]) for i in range(3)],
            above_reference=sum(r["over_reference"] for r in allrows))
    output["gap"]=output["CodeBox"]["success"]-output["plain"]["success"]
    return output


def main(root,out):
    plan,result=evidence(root)
    if not result["complete"]:
        raise ValueError("unresolved evidence")
    rows=campaign.read(root/"ledger.json")
    def subset(names):
        selected=[t for t in plan["tasks"] if t["id"] in names]
        return analyze(dict(plan,tasks=selected),[r for r in rows if r["task"] in names])
    full=analyze(plan,rows)
    if abs(full["gap"]-result["workflow"]["delta"])>1e-9:
        raise ValueError("paired comparison disagrees")
    names={t["id"] for t in plan["tasks"]}
    replacements={p.stem for p in Path("luna_extension").glob("*.case")}
    summaries=dict(all=full,extensions=subset(replacements),unexposed_original=subset(names-replacements),
                   without_disputed_family=subset(names-{"state_copy"}))
    campaign.lock(out,summaries)
    print(full)


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("study",type=Path)
    p.add_argument("out",type=Path)
    args=p.parse_args()
    main(args.study,args.out)
