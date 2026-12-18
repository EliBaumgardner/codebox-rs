"""Run real search decisions on controlled outcomes in an isolated temporary journal."""

from pathlib import Path
from tempfile import TemporaryDirectory

from promotion import campaign_gate
from promotion.common import fingerprint
from . import controller, lineage, stability

CASES = (
    "distributed",
    "concentrated",
    "clone",
    "harm",
    "protected",
    "expensive",
    "validation_loss",
    "no_transfer",
)


def panel(name, split="evolve", count=60):
    return [
        dict(
            id=f"{name}_{i}",
            family=f"{name}_{i}",
            case=fingerprint([name, i]),
            split=split,
            protected=split == "retention",
        )
        for i in range(count)
    ]


class Scripted:
    """Replace proposal, build and measurement only. Never open a real private panel."""

    def __init__(self, case, root):
        if case not in CASES:
            raise ValueError("unknown control")
        self.case = case
        self.out = root
        self.plan = dict(
            tasks=panel("common")
            + panel("anchor", "retention", 1)
            + panel("val", "val"),
            repeats=3,
            seed=171201,
            alpha=0.05,
            objective="quality",
            token_cap=200000,
        )
        self.study = dict(
            config=dict(
                scope="research",
                policies=["paired"],
                budgets=dict(lane=dict(trials=3 * (4 * 61 + 2 * 60) * 3)),
            ),
            lanes=dict(paired_recursive="paired", paired_fixed="paired"),
            blocks=[panel(f"block{i}") for i in range(3)],
            private=str(root / "synthetic.json"),
            research=panel("research", "heldout"),
        )
        self.journal = lineage.Journal(root, dict(synthetic=case))
        self.arms = {"H0": dict(sha256=fingerprint("H0"))}
        self.changes = {"H0": []}
        self.remaining_trials = {}

    def scoped(self):
        self.study["config"].update(
            policies=["paired", "stability"],
            saving=0.10,
            useful=0.05,
            target_families=[
                f"{prefix}_{i}"
                for prefix in ("common", "block0", "block1", "block2")
                for i in range(3)
            ],
        )
        self.study["lanes"].update(
            stability_recursive="stability", stability_fixed="stability"
        )
        self.study["plan"] = self.plan
        stability.validate(self.study)
        return self

    def prepare(self, lane, index, start, history):
        name = f"{lane}_{index}"
        self.changes[name] = self.changes[start] + [
            ("first", "damage", "dependent")[index]
        ]
        self.arms[name] = dict(sha256=fingerprint(self.changes[name]))
        return dict(candidate=name)

    def ablate(self, name):
        return dict(simulated=True, changes=self.changes[name])

    def counts(self, name, bucket):
        edits = self.changes[name]
        base = [0] * 20 + [1] * 20 + [2] * 20
        if self.case == "concentrated":
            return [3] * 3 + base[3:] if edits == ["first"] else base
        if not edits or self.case == "clone" or edits == ["dependent"]:
            return base
        if self.case == "harm" or "damage" in edits:
            return [0] * 60
        if self.case == "no_transfer" and bucket == "research":
            return base
        wins = 9 * len(edits)
        return [1] * wins + base[wins:]

    def measure(self, label, bucket, tasks, arms, seed):
        rows = []
        for arm, name in arms.items():
            counts = self.counts(name, bucket)
            changed = name != "H0"
            for t in tasks:
                i = int(t["id"].rsplit("_", 1)[1])
                n = counts[i]
                if t["protected"]:
                    n = 2 if changed and self.case == "protected" else 3
                if (
                    t["split"] == "val"
                    and changed
                    and self.case == "validation_loss"
                    and i == 59
                ):
                    n = 0
                for repeat in range(3):
                    passed = repeat < n
                    rows.append(
                        dict(
                            arm=arm,
                            task=t["id"],
                            repeat=repeat,
                            passed=passed,
                            status="pass" if passed else "fail",
                            tokens=100 + int(changed and self.case == "expensive"),
                        )
                    )
        self.remaining_trials[bucket] = self.remaining_trials.get(bucket, 0) + len(rows)
        return rows


def path(case, *, scoped=False):
    with TemporaryDirectory() as tmp:
        runtime = Scripted(case, Path(tmp))
        if scoped:
            runtime.scoped()
        baseline = 1 / 3
        states, history = controller.evolve(runtime, baseline, 0)
        decision = controller.conclude(runtime, states)
        runtime.journal.finish(decision)
        if decision["production"] or decision["decision"] != "retain":
            raise ValueError("research must retain production")
        return dict(
            rounds={
                lane: [
                    {
                        key: row[key]
                        for key in (
                            "candidate",
                            "edit_base",
                            "accepted",
                            "holds",
                            "paired",
                            "provisional",
                            "stability",
                        )
                        if key in row
                    }
                    for row in log
                ]
                for lane, log in history.items()
            },
            parents={lane: s["parent"] for lane, s in states.items()},
            finalists={k: v["id"] for k, v in decision["finalists"].items()},
            claims=decision.get("claims"),
            reason=decision["reason"],
            attempts=runtime.remaining_trials,
        )


def check():
    try:
        campaign_gate.eligible(dict(transport="rrsi-cli"), {}, {}, {})
    except ValueError as error:
        if "separate production qualification" not in str(error):
            raise
    else:
        raise ValueError("unexpected release eligibility")
    results = {case: path(case) for case in CASES}
    results["scoped"] = path("concentrated", scoped=True)
    return results
