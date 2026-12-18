"""Freeze the challenge panel before providing any task to a model."""

from collections import Counter
from itertools import permutations
from pathlib import Path
import random
import re
import subprocess
import sys
import tempfile

from eval_suite import campaign, workers
from .provider import MODEL, EFFORT

AREAS = ("audio", "concurrency", "plugin", "ui", "api", "build")
ARMS = ("A", "A2", "B")
ORDERS = list(permutations(ARMS))
ROOT = Path(__file__).resolve().parents[1]


def validate(tasks):
    if (
        len(tasks) != 48
        or len({t["family"] for t in tasks}) != 48
        or len({t["id"] for t in tasks}) != 48
    ):
        raise ValueError("require 48 different repair families")
    for area in AREAS:
        mix = Counter(t["demand"] for t in tasks if t["area"] == area)
        if mix != Counter(integration=2, invariant=4, design=2):
            raise ValueError("incomplete area: " + area)


def schedule(tasks, seed):
    """Alternate every arm's position across blocks for each family."""
    validate(tasks)
    rng = random.Random(seed)
    lead, rest = [], []
    for area in AREAS:
        ids = sorted(t["id"] for t in tasks if t["area"] == area)
        rng.shuffle(ids)
        lead.extend(ids[:2])
        rest.extend(ids[2:])
    first = {}
    for group in (lead, rest):
        rng.shuffle(group)
        orders = ORDERS * (len(group) // len(ORDERS))
        rng.shuffle(orders)
        first.update(zip(group, orders, strict=True))
    names = lead + rest
    queue = []
    for block in range(3):
        if block:
            rng.shuffle(names)
        for task in names:
            order = first[task]
            for arm in order[block:] + order[:block]:
                queue.append(dict(task=task, arm=arm, block=block, key=f"{task}.{block}.{arm}"))
    return queue


def panel(root):
    root = root.resolve(strict=True)
    from build_luna_panel import build

    # Only repository-authored development packs may be exposed to the provider.
    with tempfile.TemporaryDirectory() as tmp:
        canonical = Path(tmp) / "expected"
        build(canonical)
        if workers.files(root) != workers.files(canonical):
            raise ValueError("panel differs from the reviewed workload")
    specs = campaign.read(root / "tasks.json")
    validate(specs)
    retired = {
        x
        for r in campaign.read(ROOT / "evaluation_decisions.json")
        for group in r.get("panels", [])
        for x in group
    }
    for s in specs:
        if (
            not re.fullmatch("[a-zA-Z0-9_-]+", s["id"])
            or s["id"] in retired
            or s["folder"] != "tasks/" + s["id"]
            or not s["project"].strip()
            or (root / s["folder"]).resolve() != root / s["folder"]
        ):
            raise ValueError("invalid panel entry")
    tasks = campaign.load_tasks(root, specs)
    for task, spec in zip(tasks, specs, strict=True):
        folder = Path(task["folder"])
        editable = spec["editable"]
        names = set(workers.files(folder / "workspace"))
        if (
            task["id"] != spec["id"]
            or task["split"] != "evolve"
            or len(task["prompts"]) != 1
            or task["test_command"] != "sh check.sh && sh grade.sh"
            or not editable
            or len(editable) != len(set(editable))
            or set(editable) != set(workers.files(folder / "solution"))
            or names - set(editable) != set(task["forbidden_modified_paths"])
            or not set(editable) <= names
            or set(editable) & set(task["forbidden_modified_paths"])
        ):
            raise ValueError("inconsistent task scope: " + task["id"])
        controls = root / "controls" / task["id"]
        manifests = workers.files(controls)
        for variant in ("alt", "bad"):
            if set(workers.files(controls / variant)) != set(editable):
                raise ValueError("incomplete controls")
        task.update({k: spec[k] for k in ("area", "project", "demand", "editable")})
        task["controls"] = campaign.fingerprint(manifests)
    return tasks


def freeze(root, binary, image, seed, jobs):
    if not re.fullmatch(r"sha256:[0-9a-f]{64}", image) or not 1 <= jobs <= 12:
        raise ValueError("pin a local image digest and 1 to 12 workers")
    tasks = panel(root)
    code = {p.name: workers.digest(p) for p in Path(__file__).parent.glob("*.py")}
    for name in ("build_luna_panel.py", "check_luna_panel.py", "simulate_evaluation.py"):
        code[name] = workers.digest(ROOT / name)
    return dict(
        scope="development",
        model=MODEL,
        reasoning_effort=EFFORT,
        root=str(root.resolve()),
        panel_hash=campaign.fingerprint(workers.files(root)),
        image=image,
        binary=campaign._arm(ROOT, {"binary": str(binary.resolve())}),
        controller=campaign.identity(),
        luna=code,
        python=sys.version,
        seed=seed,
        jobs=jobs,
        timeout=240,
        token_cap=200_000,
        wall_seconds=2700,
        tasks=tasks,
        schedule=schedule(tasks, seed),
    )


def check_frozen(plan):
    live = freeze(
        Path(plan["root"]),
        Path(plan["binary"]["binary"]),
        plan["image"],
        plan["seed"],
        plan["jobs"],
    )
    if plan != live:
        raise ValueError("changed frozen inputs")
    actual = subprocess.check_output(
        ["docker", "image", "inspect", plan["image"], "--format", "{{.Id}}"], text=True
    ).strip()
    if actual != plan["image"]:
        raise ValueError("image mismatch")
