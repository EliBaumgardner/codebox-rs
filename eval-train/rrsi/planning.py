"""Planning diagnostics using archived controls. No simulated result grants readiness."""

from collections import Counter
from random import Random
from eval_suite import calibration
from paired import rule
from .selection import feasibility, advance


def replay(archive, inventory, paired, n=2000):
    families = archive["scored"]["families"]
    tasks = [dict(id=f, family=f, split="evolve") for f in sorted(families)]
    outcomes = {t["id"]: families[t["id"]]["outcomes"] for t in tasks}
    counts = {
        f: {a: outcomes[f][a].count("pass") for a in ("A", "A2")} for f in outcomes
    }
    comparison = {
        "tasks": {
            f: dict(baseline=dict(solved=v["A"]), candidate=dict(solved=v["A2"]))
            for f, v in counts.items()
        }
    }
    upper = calibration.headroom(
        dict(objective="quality", alpha=0.05, repeats=3, tasks=tasks), comparison
    )
    data = [x for x in paired["records"] if x["status"] != "unrun"]
    losses = []
    for f in sorted({x["family"] for x in data}):
        groups = {
            a: [x for x in data if x["family"] == f and x["arm"] == a]
            for a in ("old", "new")
        }
        if sum(x["status"] == "pass" for x in groups["old"]) > sum(
            x["status"] == "pass" for x in groups["new"]
        ):
            losses.append(
                dict(
                    family=f,
                    outcomes={
                        a: Counter(x["status"] for x in entries)
                        for a, entries in groups.items()
                    },
                    failed_after_public={
                        a: sum(
                            x["mechanism"] == "public_pass_incomplete_repair"
                            for x in entries
                        )
                        for a, entries in groups.items()
                    },
                )
            )
    p = [(sum(v.values()) + 0.5) / 7 for v in counts.values()]
    scenarios = {}
    for seed in (20261230, 20261231):
        rng = Random(seed)
        for label, move in [
            ("null", 0),
            ("drift", 0),
            ("gain", 0.10),
            ("targeted", 0.20),
            ("harm", -0.05),
            ("expensive", 0.10),
            ("retention", 0.10),
        ]:
            signals = accepted = 0
            for _ in range(n):
                gains = []
                for j, x in enumerate(p):
                    shift = rng.choice([-0.04, 0.04]) if label == "drift" else 0
                    old = max(0, min(1, x + shift))
                    new = max(
                        0,
                        min(
                            1, old + (move if label != "targeted" or j % 4 == 0 else 0)
                        ),
                    )
                    gains.append(
                        rng.binomialvariate(3, new) - rng.binomialvariate(3, old)
                    )
                gain = rule.screen(gains, 3, 0.05, True, proposals=6) == "gain"
                signals += gain
                holds = {"expensive": ["cost"], "retention": ["protected loss"]}.get(
                    label, []
                )
                decision = advance(
                    dict(parent="root", best="root", high=0, accepted=[]),
                    "simulated",
                    dict(holds=holds, scores={"child": 1}),
                    dict(nominate=gain, signal="gain" if gain else "tie", holds=[]),
                )
                accepted += decision["accepted"]
            scenarios[f"{seed}-{label}"] = dict(
                signals=signals, after_synthetic_veto=accepted, trials=n
            )
    return dict(
        ready=False,
        counts=[inventory["counts"], paired["counts"]],
        declines=losses,
        earlier_perfect_candidate=upper,
        illustrative_bounds=feasibility(0.05, 3, 1, 1, 48, 19 / 144),
        scenarios=scenarios,
        limitations="Historical controller, independent simulated draws, three repeats and six planned comparisons. No fresh families, compiled calibration or release authority.",
    )
