"""Reconcile the complete first decision using the frozen draws and exact paired tails."""
from collections import Counter
from pathlib import Path
from random import Random
from statistics import mean
import sys

from paired import rule
from promotion.common import read, fingerprint, write
from rrsi import simulation, selection, stability, qualification, transport, control_archive


def check(pool, design, seed):
    base = mean(sum(a) + sum(b) for a, b in pool.scores) / 6
    key = seed * 10000 + 5
    def block(offset, size, effect):
        panel = seed * 10000 + int(offset == 3)
        return simulation.draw(Random(key + offset), pool, size, 0, effect, "target", base, Random(panel))
    common = block(1, design["common"], .05)
    refs = block(2, design["common"], 0)
    fresh = block(3, design["fresh"], .05)
    changes = [new - old for old,new in fresh]
    observed = sum(changes) / (3 * len(fresh))
    limit = design["alpha"] / (design["lanes"] * 3)
    signal = rule.tail(changes) <= limit and observed >= rule.PLANNING_GAIN
    scores = dict(
        baseline=mean(a for a,b in refs)/3,
        best=mean(b for a,b in refs)/3,
        parent=mean(a for a,b in common)/3,
        child=mean(b for a,b in common)/3,
    )
    scores = {k: round(v*3*len(common))/(3*len(common)) for k,v in scores.items()}
    root,best = refs.spend(0,len(refs))
    before,after = common.spend(0,len(common))
    old,new = fresh.spend(0,len(fresh))
    ctrl = dict(baseline=root,best=best,parent=before)
    clean = dict.fromkeys(ctrl,False)
    relative = {k:after>v for k,v in ctrl.items()}
    valid = not selection.common_holds(scores,base,design["tolerance"],clean,clean,False)
    price = not any(relative.values())
    return Counter(all=1, gain=signal, quality=signal and valid,
                   common_and_price=signal and valid and price,
                   fresh_and_price=signal and valid and new<=old,
                   accepted=signal and valid and price and new<=old,
                   common=valid and price)

def main():
    source=Path(sys.argv[1])
    report=read(source/"summary.json")
    spec=report["design"]
    assert spec["controller"]==transport.version() and spec["qualification"]==qualification.version()
    cfg=read(Path(sys.argv[2]))
    data=control_archive.audit_inputs(cfg["inputs"],Path(cfg["native"]["inventory"]))
    assert fingerprint(data)==report["audit"]
    pool=simulation.Receipts(data["copies"]["rows"],spec["cap"])
    n=spec["design"]["pilot_searches"]
    checks=[]
    for i,start in enumerate(spec["seed_starts"]["target/observed"]):
        counts=Counter()
        for seed in range(start,start+n):
            counts.update(check(pool,spec["design"],seed))
        old=report["replications"]["target/observed"][i]["paired"]
        same=report["replications"]["target/equal"][i]["paired"]
        assert counts["accepted"]==old["first"] and counts["quality"]==same["first"]
        assert counts["gain"]==old["selector_only"] and counts["common"]==old["first_survives"]
        checks.append(counts)
    write(source/"check.json",dict(steps=checks, report=fingerprint(report)))
    print(checks)

if __name__=="__main__":
    main()

