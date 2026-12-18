"""Route fresh synthetic trials through the controller's native scoring adapter."""

from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path
import sys
from tempfile import TemporaryDirectory

from promotion.common import read, write, fingerprint
from rrsi import (
    control_paths,
    controller,
    qualification,
    transport,
    winner,
    winner_study,
)
from rrsi.validation_receipts import AREAS, World

LANE = "stability_recursive"


def panels(design):
    def panel(name, size, areas):
        return [
            dict(t, area=areas[i * len(areas) // size])
            for i, t in enumerate(control_paths.panel(name, "val", size))
        ]

    return dict(
        primary=panel("primary", design.primary, AREAS),
        protected=control_paths.panel("protected", "retention", design.protected // 3),
        **{a: panel(a, design.recheck, [a]) for a in AREAS},
    )


def receipt(arm, task, i, r):
    ok = r.status == "pass"
    return dict(
        arm=arm,
        task=task["id"],
        repeat=i,
        status=r.status,
        passed=ok,
        verified_delivery=ok,
        tokens=r.tokens,
    )


def check(job):
    pool, spec = job
    design = winner.Design(**spec["design"])
    tally = Counter()
    example = None
    with TemporaryDirectory() as root:
        # An inconclusive common screen is held fixed. No compiled binary,
        # new solver outcome, real delivery or live qualification is implied.
        runtime = control_paths.Scripted("clone", Path(root)).scoped()
        runtime.study["config"]["scope"] = "development"
        runtime.study["config"]["budgets"]["winner"] = dict(trials=spec["attempts"])
        runtime.study["finalist"] = dict(
            lane=LANE, rounds=[0], design=spec["design"], panels=panels(design)
        )
        start = spec["seed"]
        prototype = winner_study.Search(pool, spec, start)
        states, history = controller.evolve(
            runtime, prototype.high, prototype.tolerance
        )
        assert not history[LANE][0].get("provisional") and not states[LANE]["accepted"]
        (name,) = states[LANE]["shortlist"]

        def measure(label, bucket, tasks, arms, seed):
            assert (
                bucket == "winner"
                and read(runtime.out / "winner-lock.json")["name"] == name
            )
            panel = label.split("/")[1]
            stage = 100 if panel == "primary" else 101
            world = World(pool, "raw", trial * 1000 + stage, spec["generator"])
            world.ids[name] = 1
            output = []
            for arm in arms:
                if panel == "protected":
                    samples = list(pool.anchor) * len(tasks)
                else:
                    samples = []
                    change = (
                        0.05 if arm == name and spec["scenario"] == "broad" else 0.0
                    )
                    size = len(tasks) if panel == "primary" else len(tasks) * len(AREAS)
                    world.draw(8, arm, size, (change,) * len(AREAS), samples)
                    if panel != "primary":
                        offset = AREAS.index(panel) * 3 * len(tasks)
                        samples = samples[offset : offset + 3 * len(tasks)]
                output.extend(
                    receipt(arm, tasks[i // 3], i % 3, r) for i, r in enumerate(samples)
                )
            tally["tokens"] += sum(r["tokens"] for r in output)
            tally["trials"] += len(output)
            return output

        runtime.measure = measure
        for trial in range(start, start + spec["starts"]):
            baseline = winner_study.Search(pool, spec, trial)
            expected = baseline.evaluate(design)
            prior = tally.copy()
            result = controller.conclude(runtime, states)
            decision = result["development_winner"]
            assert not result["production"] and result["decision"] == "retain"
            assert states[LANE]["parent"] == "H0"
            assert decision["accepted"] == bool(expected["accepted"])
            assert tally["tokens"] - prior["tokens"] == baseline.tokens
            assert tally["trials"] - prior["trials"] == baseline.trials
            tally["n"] += 1
            tally["accepted"] += decision["accepted"]
            if example is None and decision["accepted"]:
                example = dict(seed=trial, decision=decision)
    return dict(spec=spec, counts=tally, first_acceptance=example)


def main(protocol, inventory, frozen, out):
    plan = read(frozen)
    assert plan["versions"]["controller"] == transport.version()
    assert plan["versions"]["qualification"] == qualification.version()
    selected = [
        s
        for s in plan["schedule"]
        if s["scenario"] in ("broad", "null")
        and s["count"] == 1
        and s["design"]["primary"] == 258
        and s["design"]["price"] == "efficiency"
    ]
    assert len(selected) == 8
    schedule = [dict(s, seed=s["seed"] + 30000000, starts=500) for s in selected]
    out.mkdir()
    write(out / "frozen.json", dict(versions=plan["versions"], schedule=schedule))
    pool, inputs = winner_study.controls(protocol, inventory)
    with ProcessPoolExecutor(max_workers=4) as workers:
        rows = list(workers.map(check, [(pool, s) for s in schedule]))
    report = dict(
        rows=rows,
        versions=plan["versions"],
        inputs=inputs,
        scope="scripted prelude and resampled outcomes",
    )
    write(out / "controller.json", report)
    print(fingerprint(report), [r["counts"]["accepted"] for r in rows])


if __name__ == "__main__":
    main(*map(Path, sys.argv[1:]))
