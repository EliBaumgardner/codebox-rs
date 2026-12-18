"""Replay verified historical controls with the current controller. No model calls."""
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
import sys

from promotion.common import digest, fingerprint, read, write
from rrsi import control_archive, qualification, simulation, transport
from simulate_evaluation import interval

SEEDS = (1731000000, 1732000000)
N = 10000
CASES = ("target", "alternative", "threshold", "large", "null", "harm", "protected")
METRICS = ("first_survives","selector_only","first","first_provisional","discovery","any_false","any_harm")
POLICIES = ("paired","stability","explore")


def sample(job):
    pool, design, case, start, cost = job
    scenario = case
    if cost == "equal":
        pool.records = [[(3, missing) for tokens, missing in pair] for pair in pool.records]
    results = simulation.compare(pool, design, scenario, 3, range(start, start + N))
    return {
        name: {key: round(N * results[name]["means"][key]) for key in METRICS}
        for name in POLICIES
    }


def run(path, destination):
    code = transport.version()
    scoring = qualification.version()
    protocol = read(path)
    if digest(path) != "b84547ad5aa6f8f940900d9c55a51b801df1ef5a8132fa4db1524621f2554a73":
        raise ValueError("study drift")
    config = protocol["native"]
    design = protocol["design"].copy()
    design["pilot_searches"] = N
    jobs = {f"{case}/{cost}": [s + i * N for s in SEEDS]
            for i, case in enumerate(CASES)
            for cost in (("observed", "equal") if case == "target" else ("observed",))}
    spec = dict(design=design, seed_starts=jobs, protocol=digest(path),
                script=digest(Path(__file__)), controller=code, qualification=scoring,
                cap=config["token_cap"], scenarios=simulation.SCENARIOS,
                study=digest(Path(__file__).with_name("acceptance-study.md")))
    write(destination / "design.json", spec)
    audited = control_archive.audit_inputs(protocol["inputs"], Path(config["inventory"]))
    pool = simulation.Receipts(audited["copies"]["rows"], config["token_cap"])
    outputs = {key:[] for key in jobs}
    tasks = []
    for key, starts in jobs.items():
        case, cost = key.split("/")
        tasks.extend((pool, design, case, start, cost) for start in starts)
    with ProcessPoolExecutor(max_workers=4) as workers:
        for job, result in zip(tasks, workers.map(sample, tasks), strict=True):
            label = job[2] + "/" + job[-1]
            outputs[label].append(result)
            print(label, job[3], result["paired"]["first"],result["stability"]["first"],flush=True)
    if transport.version()!=code or qualification.version()!=scoring:
        raise ValueError("controller drift")
    combined = {}
    for key, batches in outputs.items():
        combined[key] = {}
        for policy in POLICIES:
            combined[key][policy] = {metric:interval(sum(b[policy][metric] for b in batches), N*len(SEEDS)) for metric in METRICS}
    data = dict(design=spec, inputs=audited["identity"]["inputs"], audit=fingerprint(audited),
                replications=outputs, pooled=combined, starts_per_case=N*len(SEEDS),
                live_search=False, production=False, scope="offline development")
    write(destination / "summary.json",data)
    print(fingerprint(data))


if __name__ == "__main__":
    run(Path(sys.argv[1]), Path(sys.argv[2]))

