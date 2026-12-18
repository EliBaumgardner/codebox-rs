"""Exploratory horizon check only. No selection, proposed edits or final seeds."""
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
import sys
from promotion.common import read, write, digest
from rrsi import study, simulation, winner_study, transport, qualification, refine

def main(protocol,inventory,manifest,out):
    spec=study.refinement_plan(read(manifest))
    cfg=spec["designs"][2]
    if cfg["check"]!="weakest" or cfg["primary"]!=72:
        raise ValueError("unexpected reference design")
    plan=dict(prediction="More rounds may accumulate improvements when every step helps, while also accumulating hidden harm. Compare fixed and inherited finalists on matched independent draws. A failure on mixed work rules out a general benefit.",
        seeds=32,first=3390000000,controller=transport.version(),qualification=qualification.version(),schedule=digest(manifest),code=digest(Path(__file__)),
        cases=["sustained","mixed","null","hidden","enabling"],horizons=list(simulation.HORIZONS),
        generators=["triples","draws"],live_search=False,production=False,scope="diagnostic")
    out.mkdir(mode=0o700)
    write(out/"plan.json",plan)
    pool,inputs=winner_study.controls(protocol,inventory)
    jobs=[]
    for h in plan["horizons"]:
        for g in plan["generators"]:
            d=dict(cfg,rounds=h,generator=g,protocol=spec["version"],**{k:spec[k] for k in ("alpha","tolerance","margin","validation")})
            for case in plan["cases"]:
                jobs.append((pool,d,case,plan["first"]+len(jobs)*plan["seeds"],plan["seeds"],1600,out))
    with ProcessPoolExecutor(max_workers=4) as workers:
        rows=list(workers.map(refine.batch,reversed(jobs)))
    if transport.version()!=plan["controller"] or qualification.version()!=plan["qualification"]:
        raise ValueError("drift")
    write(out/"results.json",dict(plan=plan,inputs=inputs,rows=rows))
    print("Diagnostic only",sum(r["n"] for r in rows))
if __name__=="__main__":
    main(*map(Path,sys.argv[1:]))
