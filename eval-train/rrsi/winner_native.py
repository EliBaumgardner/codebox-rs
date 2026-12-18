"""Use the development decision on reserved tasks with native verified receipts."""

from collections import Counter
from eval_suite import campaign
from promotion.common import read
from . import winner
from .validation_receipts import AREAS


def load(path, lanes, rounds):
    config = read(path)
    if (
        set(config) != {"lane", "rounds", "design", "panels"}
        or config["lane"] not in lanes
    ):
        raise ValueError("declare a single development lane")
    indices = config["rounds"]
    if (
        not indices
        or any(type(i) is not int or not 0 <= i < rounds for i in indices)
        or sorted(set(indices)) != indices
    ):
        raise ValueError("freeze unique proposal rounds in order")
    design = winner.Design(**config["design"])
    capacity = design.capacity(len(indices))
    if design.protected % winner.REPEATS:
        raise ValueError("reserve whole protected families")
    layout = {
        "primary": (design.primary, 0),
        "protected": (0, design.protected // winner.REPEATS),
    }
    layout.update({f"screen{i}": (size, 1) for i, size in enumerate(design.stages)})
    layout.update({area: (design.recheck, 0) for area in AREAS})
    if set(config["panels"]) != set(layout):
        raise ValueError("reserve all possible rechecks")
    panels = {}
    for label, (size, anchors) in layout.items():
        tasks = campaign.load_tasks(path.parent, config["panels"][label])
        ordinary = [t for t in tasks if not t["protected"]]
        expected = (
            Counter({label: size})
            if label in AREAS
            else Counter({a: size // len(AREAS) for a in AREAS})
        )
        if (
            len(tasks) != size + anchors
            or any(t["split"] != "val" for t in ordinary)
            or Counter(t["area"] for t in ordinary) != expected
        ):
            raise ValueError("unbalanced confirmation panel")
        panels[label] = tasks
    return dict(config, panels=panels, capacity=capacity)


def admissible(rows, tasks, paired, cap):
    """A frozen proposal may be independently measured even if inconclusive."""
    anchors = {t["id"] for t in tasks if t["protected"]}
    if not anchors or any(
        r.get("hard_failure")
        or r.get("over_reference")
        or r.get("receipt") is False
        or not 0 < r["tokens"] <= cap
        or (r["task"] in anchors and not r["passed"])
        for r in rows
    ):
        return False
    if paired is None:
        return True
    return paired["signal"] not in ("harm", "veto", "invalid") and not set(
        paired["holds"]
    ).difference({"increased tokens"})


def grades(tasks, arms, rows, cap):
    expected = {
        (a, t["id"], i) for a in arms for t in tasks for i in range(winner.REPEATS)
    }
    wins, cost = Counter(), Counter()
    for row in rows:
        key = a, task, i = row["arm"], row["task"], row["repeat"]
        if (
            key not in expected
            or type(i) is not int
            or type(row["tokens"]) is not int
            or not 0 < row["tokens"] <= cap
            or row.get("over_reference")
            or row.get("hard_failure")
            or row.get("receipt") is False
            or row["status"] not in ("pass", "fail", "missing_edit")
            or row["passed"] is not (row["status"] == "pass")
            or row.get("verified_delivery") is not row["passed"]
        ):
            raise ValueError("invalid confirmation receipt")
        expected.remove(key)
        wins[a, task] += row["passed"]
        cost[a, task] += row["tokens"]
    if expected:
        raise ValueError("incomplete confirmation receipts")
    regular = sorted(
        (t for t in tasks if not t["protected"]),
        key=lambda t: (AREAS.index(t["area"]), t["id"]),
    )
    anchors = [t["id"] for t in tasks if t["protected"]]
    return {
        a: winner.Grade(
            tuple(wins[a, t["id"]] for t in regular),
            sum(cost[a, t["id"]] for t in regular),
            all(wins[a, t] == winner.REPEATS for t in anchors),
        )
        for a in arms
    }


class Native:
    def __init__(self, runtime, state):
        self.runtime = runtime
        self.panels = runtime.study["finalist"]["panels"]
        self.trial_limit = runtime.study["config"]["budgets"]["winner"]["trials"]
        self.high = state["high"]
        self.tolerance = state["tolerance"]
        self.locked = None

    def measure(self, label, names):
        if label.startswith("screen"):
            if self.locked is not None:
                raise ValueError("late screening")
        elif self.locked is None or names != [self.locked]:
            raise ValueError("unlocked finalist")
        tasks = self.panels[label]
        arms = {a: a for a in [winner.ROOT, *names]}
        seed = self.runtime.plan["seed"] + 20000 + sorted(self.panels).index(label)
        rows = self.runtime.measure("winner/" + label, "winner", tasks, arms, seed)
        return grades(tasks, arms, rows, self.runtime.plan["token_cap"])

    def screen(self, index, names, size):
        return self.measure(f"screen{index}", names)

    def freeze(self, name):
        if self.locked is not None:
            raise ValueError("second finalist")
        campaign.lock(
            self.runtime.out / "winner-lock.json",
            dict(name=name, sha256=self.runtime.arms[name]["sha256"]),
        )
        self.locked = name

    def protect(self, name, size):
        return all(g.protected_ok for g in self.measure("protected", [name]).values())

    def primary(self, name, size):
        observed = self.measure("primary", [name])
        return observed[winner.ROOT], observed[name]

    def recheck(self, name, area, size):
        observed = self.measure(area, [name])
        return observed[winner.ROOT], observed[name]


def conclude(runtime, states):
    spec = runtime.study["finalist"]
    state = states[spec["lane"]]
    names = state.get("shortlist", [])
    if len(names) != len(spec["rounds"]):
        return dict(
            accepted=False, holds=["incomplete eligible pool"], winner=winner.ROOT
        )
    return winner.choose(Native(runtime, state), names, winner.Design(**spec["design"]))
