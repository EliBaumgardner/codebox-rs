"""Recompute eligibility from immutable development records and a locked design."""

from pathlib import Path
from concurrent.futures import ProcessPoolExecutor
from paired import rule, validate, run
from promotion.common import read, write, digest, fingerprint
from . import planning, simulation as sim, selectors

INPUTS = {
    "history": "7350dbfa32be2659e21822447930a5e09dcd7efb1a66a7472c6b36ecc081ccb7",
    "inventory": "b5273057c4e6ed881084cb8a876b1922d731b7214a065b468d6c612433327ae6",
    "paired": "5b9311261f850714e74cd065b5a954f892356048ebcf329506090941145262fe",
    "ledger": "49dc57a4d7cf99d2a163d1a51b02d42de70c78c72a4e858f4162baf0da8bcf04",
    "protocol": "cb50712e97804db293b4c07331b98e867f3c15d4c19c67f1dba478357632f01a",
}


def version():
    base = Path(__file__).resolve().parents[1]
    files = [
        base / n
        for n in (
            "simulate_evaluation.py",
            "rrsi/selection.py",
            "rrsi/parent_policy.py",
            "rrsi/refine.py",
            "rrsi/trajectories.py",
            "rrsi/stability.py",
            "rrsi/winner.py",
            "rrsi/winner_study.py",
            "rrsi/winner_native.py",
            "rrsi/validation_receipts.py",
            "rrsi/lineage.py",
            "slate.py",
            "rrsi/control_archive.py",
            "rrsi/luna_branches.py",
            "rrsi/readiness.py",
            "luna/cli_study.py",
            "rrsi/transport.py",
            "luna/completion.py",
            "luna/lifetime.py",
            "rrsi/qualification.py",
            "rrsi/__main__.py",
            "rrsi/bench_pair.py",
            "drive_rrsi.py",
            "rrsi/acceptance.py",
            "rrsi/acceptance_study.py",
            "rrsi/objectives.py",
            "rrsi/case_selection.py",
            "rrsi/objective_fixtures.py",
            "reach.py",
            "reach_kernel.py",
            "callrecord.py",
            "luna_reach.py",
            "rule_generation.py",
            "rrsi_gen.py",
            "rrsi/rules.py",
            "objective_report.py",
            "rrsi/simulation.py",
            "rrsi/planning.py",
            "rrsi/selectors/__init__.py",
            "paired/rule.py",
            "paired/validate.py",
            "paired/run.py",
            "luna/report.py",
            "rrsi/controller.py",
            "rrsi/study.py",
            "eval_suite/campaign.py",
            "eval_suite/workers.py",
            "eval_suite/calibration.py",
            "eval_suite/comparison.py",
        )
    ]
    return fingerprint([digest(p) for p in files])


def archived(paths):
    if {k: digest(Path(v)) for k, v in paths.items()} != INPUTS:
        raise ValueError("archive drift")
    data = {k: read(Path(v)) for k, v in paths.items()}
    history, inventory, paired = data["history"], data["inventory"], data["paired"]
    ledger, protocol = data["ledger"], data["protocol"]
    rows = [r for r in ledger if r["status"] != "unrun"]
    if (
        len(inventory["records"]) != 432
        or len(rows) != 288
        or len(ledger) != 576
        or paired["ledger"] != INPUTS["ledger"]
    ):
        raise ValueError("assignment inventory")
    old = planning.replay(history, inventory, paired, n=0)["earlier_perfect_candidate"]
    copies = validate.replay(history)["observations"]
    folder = Path(paths["ledger"]).parent
    if run.audited(protocol, folder) != ledger:
        raise ValueError("assignment receipt drift")
    adapter = rule.assess(
        protocol["tasks"],
        rows,
        looks=protocol["looks"],
        seed=protocol["seed"],
        proposals=protocol["proposals"],
    )
    if adapter != read(folder / "look-3.json")["decision"]:
        raise ValueError("historical decision drift")
    if (
        old["attainable"]
        or abs(old["best_sign_tail"] - 0.41190147399902344) > 1e-12
        or any(v["signal"] == "gain" for v in copies.values())
        or adapter["observed_passes"] != {"old": 99, "new": 118}
        or adapter["signal"] != "gain"
        or adapter["nominate"]
        or adapter["tokens"] != {"old": 7035924, "new": 10218473}
        or "over reference budget" not in adapter["holds"]
    ):
        raise ValueError("failed historical replay")
    return history, dict(
        old=old,
        copies=copies,
        adapter=adapter,
        inventory=432,
        inventory_plan=inventory["plan"],
        inventory_ledger=inventory["ledger"],
        excluded=list(history["excluded"]),
        source_family_map=history["plan"],
        assigned=576,
        executed=288,
        unrun=288,
        inputs=INPUTS,
        protocol={
            k: protocol[k]
            for k in (
                "model",
                "revision",
                "reasoning_effort",
                "seed",
                "looks",
                "controller",
                "image",
                "transport",
                "cli",
                "panel_hash",
                "token_cap",
            )
        },
    )


def winner_check(report):
    benefit = []
    risks = []
    for row in report["pooled"]:
        spec = row["spec"]
        if (
            spec["scenario"] == "broad"
            and spec["useful"] == 1
            and spec["count"] == 1
            and spec["design"]["price"] == "efficiency"
        ):
            benefit.append(row["estimates"]["useful"]["mc95"][0])
        risks.append(row["estimates"]["unsafe"]["mc95"][1])
    return dict(
        report=fingerprint(report),
        searches=sum(r["counts"]["n"] for r in report["rows"]),
        lowest_useful_lower=min(benefit, default=None),
        highest_unsafe_upper=max(risks),
        live_search=False,
        production=False,
        selected=[],
    )


def evaluate(report):
    design = report["design"]
    failures = {p: [] for p in selectors.POLICIES}
    for p in failures:
        for h in design["horizons"]:
            for name in sim.SCENARIOS:
                row = report["results"][f"{h}/{name}"][p]
                if row["completed"] != sim.FINAL:
                    failures[p].append(f"{h}/{name} incomplete")
                if name in ("null", "drift") and row["bounds"]["risk_upper"] > 0.05:
                    failures[p].append(
                        f"{h}/{name} false-advance upper bound exceeds 5%"
                    )
                if (
                    name in ("target", "alternative")
                    and row["bounds"]["first"][0] < 0.8
                ):
                    failures[p].append(f"{h}/{name} detection lower bound below 80%")
                if name in ("protected", "expensive") and row["means"]["accepted"]:
                    failures[p].append(f"{h}/{name} veto failed")
    if not design.get("target_count"):
        failures["stability"].append("no declared target scope")
    candidates = selectors.POLICIES
    if design.get("target_count"):
        candidates = ("paired", "stability")
    eligible = [p for p in candidates if not failures[p]]
    if design["stage"] != "final" or set(design["horizons"]) != set(sim.HORIZONS):
        eligible = []
    chosen = []
    if "paired" in eligible:
        chosen.append("paired")
        for p in eligible[1:] if design.get("lanes") == 4 else []:
            if all(
                report["results"][f"{h}/mixed"][p]["paired_interval"][0]
                > design["useful"]
                for h in design["horizons"]
            ):
                chosen.append(p)
                break
            if all(
                report["results"][f"{h}/mixed"][p]["paired_interval"][0]
                >= -design["noninferiority"]
                and report["results"][f"{h}/mixed"][p]["saving_interval"][0]
                >= design["saving"]
                for h in design["horizons"]
            ):
                chosen.append(p)
                break
    return dict(
        version=version(),
        scope="offline",
        report=fingerprint(report),
        selected=chosen,
        failures=failures,
        production=False,
    )


def job(args):
    pool, design, name, h, seeds = args
    return f"{h}/{name}", sim.compare(pool, design, name, h, seeds)


def compute(config):
    design = config["design"]
    targets = design.get("target_count", 0)
    if (
        set(design) - {"target_count"}
        != {
            "alpha",
            "fresh",
            "common",
            "protected",
            "lanes",
            "tolerance",
            "horizons",
            "stage",
            "useful",
            "noninferiority",
            "saving",
            "searches",
            "pilot_searches",
        }
        or design["stage"] not in ("development", "final")
        or design["lanes"] not in (2, 4)
        or not 0 < design["alpha"] <= 0.05
        or any(
            type(design[k]) is not int or design[k] < 1
            for k in ("common", "protected", "searches", "pilot_searches", "fresh")
        )
        or not 0 <= design["tolerance"] <= 1
        or design["fresh"] < 2
        or type(targets) is not int
        or not 0 <= targets < min(design["common"], design["fresh"])
        or (targets and design["lanes"] != 4)
        or any(not 0 < design[k] < 1 for k in ("useful", "noninferiority", "saving"))
        or not design["horizons"]
        or not set(design["horizons"]) <= set(sim.HORIZONS)
    ):
        raise ValueError("invalid simulation design")
    history, replay = archived(config["inputs"])
    pool = sim.population(history)
    pricing = "Equal token units except cost stresses. Historical grades."
    if "native" in config:
        from . import control_archive

        spec = config["native"]
        if set(spec) != {"token_cap", "inventory"}:
            raise ValueError("invalid prospective cost study")
        archived_data = control_archive.audit_inputs(
            config["inputs"], Path(spec["inventory"])
        )
        pool = sim.Receipts(archived_data["copies"]["rows"], spec["token_cap"])
        replay["native"] = dict(
            scoring="verified-delivery-v1",
            token_cap=spec["token_cap"],
            receipts=fingerprint(archived_data),
            unresolved_overruns=sum(
                r["over_reference"] for r in archived_data["adapter"]["rows"]
            ),
        )
        pricing = "Verified unchanged triples and charges. Injected changes keep prices except explicit cost stress. Historical adapter overruns reported separately."
    seed = 918000000 if design["stage"] == "final" else 417000000
    jobs = []
    schedule = {}
    for h in design["horizons"]:
        for index, name in enumerate(sim.SCENARIOS):
            n = design["pilot_searches"] if h == 3 else design["searches"]
            if n > sim.FINAL:
                raise ValueError("exceeds seed allocation")
            start = seed + 1000000 * h + index * sim.FINAL
            schedule[f"{h}/{name}"] = dict(first=start, count=n)
            jobs.append((pool, design, name, h, range(start, start + n)))
    with ProcessPoolExecutor(max_workers=3) as workers:
        results = dict(workers.map(job, sorted(jobs, key=lambda j: -len(j[-1]) * j[3])))
    return dict(
        design=design,
        seeds=schedule,
        replay=replay,
        results=results,
        version=version(),
        assumptions="Whole unchanged family vectors with randomized orientation. Three draws. Stable anchors. Independent alternative. No live pricing. "
        + pricing,
        uncertainty="Simultaneous two-sided Hoeffding bounds. Search seed is the unit.",
    )


def compare(config_path, out):
    cfg = read(config_path)
    out.mkdir(mode=0o700, parents=True)
    write(out / "protocol.json", dict(cfg, version=version()))
    report = compute(cfg)
    write(out / "selector-report.json", report)
    result = evaluate(report)
    write(out / "qualification.json", result)
    return result


def verify(folder, study):
    cfg = read(folder / "protocol.json")
    if cfg["version"] != version():
        raise ValueError("changed selector or scoring protocol")
    d = cfg["design"]
    p = study["plan"]
    c = study["config"]
    if (
        p["repeats"] != 3
        or p["alpha"] != d["alpha"]
        or len(study["blocks"]) not in d["horizons"]
        or any(len(b) != d["fresh"] for b in study["blocks"])
        or d["common"] != sum(t["split"] == "evolve" for t in p["tasks"])
        or d["protected"] != sum(t["protected"] for t in p["tasks"])
        or d["lanes"] != len(study["lanes"])
        or d.get("target_count", 0) != study.get("target_count", 0)
        or any(d[k] != c[k] for k in ("useful", "noninferiority", "saving"))
    ):
        raise ValueError("incompatible qualification")
    report = read(folder / "selector-report.json")
    result = evaluate(report)
    if result != read(folder / "qualification.json") or report["design"] != d:
        raise ValueError("changed qualification")
    replay = report["replay"]["protocol"]
    native = report["replay"].get("native", {})
    if (
        any(
            p[k] != replay[k]
            for k in ("model", "revision", "reasoning_effort", "image")
        )
        or native.get("scoring") != "verified-delivery-v1"
        or native.get("scoring") != p.get("scoring")
        or native.get("token_cap") != p["token_cap"]
    ):
        raise ValueError("changed model, worker, delivery or prospective cost protocol")
    if c["policies"] != result["selected"]:
        reasons = [msg for msg in result["failures"]["paired"] if "detection" in msg]
        raise ValueError(
            "unqualified selection policy: "
            + (reasons or ["no locked eligible design"])[0]
        )
    # Known repairs may supply common development failures but cannot
    # provide an independent vote under a new id or family name.
    exposed = [
        r
        for name in ("inventory", "paired")
        for r in read(Path(cfg["inputs"][name]))["records"]
    ]
    for field in ("case", "family"):
        retired = {r[field] for r in exposed}
        independent = (
            [t for t in p["tasks"] if t["split"] != "evolve"]
            + sum(study["blocks"], [])
            + study["research"]
            + study.get("winner_tasks", [])
        )
        if any(t[field] in retired for t in independent):
            raise ValueError("exposed " + field + " in independent allocation")
    if compute(cfg) != report:
        raise ValueError("qualification replay mismatch")
    return result


def refinement_check(rows, spec, policy):
    """Simultaneous whole-search checks. A research result cannot select V2 lanes."""
    failures = set()
    for x in rows:
        lane = x["lanes"][policy + "_recursive"]
        if x["case"] in ("target", "alternative") and lane["first_bounds"][0] < 0.80:
            failures.add("five-point detection")
        if (
            x["case"]
            in (
                "null",
                "drift",
                "mixed",
                "hidden",
                "cumulative",
                "intermittent",
                "offset",
                "overfit",
                "wrong_scope",
            )
            and x["joint"][policy][1] > 0.05
        ):
            failures.add("whole-search risk")
        if x["case"] in ("expensive", "protected") and any(
            x["lanes"][policy + "_" + mode]["counts"].get("accepted", 0)
            for mode in ("recursive", "fixed")
        ):
            failures.add("hard veto")
        if x["case"] == "mixed":
            if (
                lane["transfer"][0] <= 0
                or x["inheritance"][policy][0] <= 0
                or not lane["accumulated"]
            ):
                failures.add("transfer or inheritance")
            if policy != "paired" and x["selection"][policy][0] <= spec["useful"]:
                failures.add("quality superiority")
        if lane["stops"] and x["case"] not in ("invalid", "overrun", "expensive"):
            failures.add("incomplete evidence")
    return sorted(failures)

def shadow_design():
    """Development stress only. Use new seeds for any independent qualification."""
    from .objectives import seal
    return seal(dict(version=version(), horizons=list(sim.HORIZONS), starts=512, families=48,
                     scenarios=["target", "null", "hidden", "protected", "cost_only", "expensive",
                                "missing", "slow_loss", "dormant"],
                     base=34/48, minimum=.02, discordance=45/135, limit=12000, seed=20261219092,
                     scope="delivery development", authority=False))


def _upper(count, n, tail):
    """One-sided binomial limit by inverting the lower tail."""
    from math import comb
    if count == n:
        return 1.
    lo, hi = 0., 1.
    choose = [comb(n, k) for k in range(count+1)]
    for _ in range(48):
        p = (lo+hi)/2
        if sum(c*p**i*(1-p)**(n-i) for i, c in enumerate(choose)) > tail:
            lo = p
        else:
            hi = p
    return hi


def _shadow_cell(args):
    from collections import Counter
    design, h, name = args
    n = design["starts"]
    tail = .05/(2 * len(design["horizons"]) * len(design["scenarios"]))
    counts = Counter()
    for i in range(n):
        counts.update(sim.objective_trial(design, h, name, f'{design["seed"]}/{h}/{name}/{i}'))
    return f"{h}/{name}", dict(counts, first=counts["first"], any_unsafe=counts["any_unsafe"], starts=n,
                               sensitivity_lower=1-_upper(n-counts["first"], n, tail),
                               risk_upper=_upper(counts["any_unsafe"], n, tail))


def shadow_evaluate(lock, expected):
    from .objectives import verify
    design = verify(lock, expected)
    if lock != shadow_design():
        raise ValueError("stale or amended development design")
    cells = [(design, h, name) for h in design["horizons"] for name in design["scenarios"]]
    with ProcessPoolExecutor(max_workers=4) as pool:
        rows = dict(pool.map(_shadow_cell, cells))
    failures = [k for k, r in rows.items() if
                (r["sensitivity_lower"] < .8 if k.endswith("/target") else r["risk_upper"] > .05)]
    return dict(design=lock, results=rows, failed=failures, qualified=False, dispatch=False,
                status="development hold" if failures else "independent qualification required")

def acceptance_study(args):
    """Freeze once, check development selection, then use disjoint final samples."""
    from . import acceptance_study as study
    from .objectives import save, verify

    if args.phase == "freeze":
        result = study.design()
    else:
        lock = read(args.design)
        verify(lock, args.digest)
        if args.phase == "develop":
            result = study.develop(lock, args.jobs)
        else:
            result = study.qualify(lock,read(args.development),args.selection,args.jobs)
    save(args.out, result)
    return {k: result[k] for k in ("sha256","selected","failed","delivery_simulation_passed") if k in result}
