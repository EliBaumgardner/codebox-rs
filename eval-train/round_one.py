"""One development-only RRSI observation. No selector, parent update, or private data."""

from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from itertools import permutations
import json
from pathlib import Path
import random
import shutil
from statistics import median
import subprocess
import sys
import time

from eval_suite import campaign, workers
from luna import cli_host, completion, production
from luna.__main__ import verified_controls
from promotion.common import digest, fingerprint, read, write
from rrsi import build, lineage, readiness, transport, selection, stability
import round_idea as idea

ARMS = ("H0", "copy", "child")
SEED = 2026121719
CAP = idea.LIMIT
REPEATS = 2
CALLS = 6
TIMEOUT = 240
WALL = 2700
N = REPEATS * len(idea.TASKS) * len(ARMS)
BUDGET = dict(tokens=N * CAP, calls=N * CALLS, trials=N)
ROOT = Path.cwd().parent
RUNS = Path.home() / "runs"


def schedule():
    rng = random.Random(SEED)
    orders = list(permutations(ARMS))
    rng.shuffle(orders)
    groups = []
    for index in range(REPEATS):
        tasks = list(idea.TASKS)
        rng.shuffle(tasks)
        for task in tasks:
            groups.append([dict(arm=a, task=task, repeat=index) for a in orders.pop()])
    return groups


def binary(root, label):
    path = root / label / "rig"
    info = read(path.parent / "build.json")
    if digest(path) != info["sha256"] or not info.get("log"):
        raise ValueError("executable drift")
    return dict(binary=str(path), sha256=info["sha256"])


def manifest(host, release, target_families=None):
    if (
        set(host) != {"version", "cli_sha256", "host_sha256"}
        or host["host_sha256"] != cli_host.host_digest()
    ):
        raise ValueError("unexpected operator")
    production.production_binary(release, Path.home() / "promotions")
    source = build.identity(ROOT / "current")
    compiled = read(ROOT / "builds.json")
    arms = {a: binary(ROOT, a) for a in ARMS[:2]}
    if (
        source != compiled["source"]
        or arms["H0"]["sha256"] != arms["copy"]["sha256"]
        or any(
            compiled[a] != read(ROOT / a / "build.json")
            or compiled[a]["source"] != source
            for a in arms
        )
    ):
        raise ValueError("root reproduction failed")
    panel = RUNS / "luna-paired.bNyMYdB6/study"
    previous = read(panel / "plan.json")
    verified_controls(panel, previous)
    tasks = []
    for name in idea.TASKS:
        (t,) = [
            t for t in previous["tasks"] if t["id"] == name and t["split"] == "evolve"
        ]
        if campaign.fingerprint(workers.files(Path(t["folder"]))) != t["sha256"]:
            raise ValueError("changed task")
        controls = read(panel / "controls" / name / "results.json")["controls"]
        if not all(
            controls[v]["ok"]
            for v in ("reference", "alternative", "starter", "incomplete")
        ):
            raise ValueError("unqualified fixture")
        tasks.append(t)
    targets = target_families or []
    families = {t["family"] for t in tasks}
    if targets and (len(set(targets)) != len(targets) or not set(targets) < families):
        raise ValueError("expected a proper subset of frozen families")
    image = previous["image"]
    if (
        subprocess.check_output(
            ["docker", "image", "inspect", image, "--format", "{{.Id}}"], text=True
        ).strip()
        != image
    ):
        raise ValueError("worker drift")
    return dict(
        scope="one development observation only",
        target_families=targets,
        release=release,
        source=source,
        root_builds=fingerprint(compiled),
        arms=arms,
        tasks=tasks,
        token_cap=CAP,
        model="gpt-6-luna",
        revision="gpt-6-luna",
        reasoning_effort="low",
        transport="rrsi-cli",
        delivery="state-aware",
        transport_digest=transport.version(),
        cli=host,
        solver=dict(host, repair_profile="review"),
        image=image,
        timeout=TIMEOUT,
        summary=idea.history(RUNS),
        proposer=digest(Path(idea.__file__)),
        runner=digest(Path(__file__)),
        builder=digest(Path("round_build.py")),
        protocol=digest(Path(idea.POLICY)),
        schedule=schedule(),
        repeats=REPEATS,
        solver_limits=BUDGET,
        wall=WALL,
        calls_per_trial=CALLS,
        proposal_calls=2,
        reference_tokens=(N + 2) * CAP,
    )


def scripted(plan, dest):
    task = next(t for t in plan["tasks"] if t["id"] == "live_rule")
    return readiness.controls(
        dict(plan, arms=dict(baseline=plan["arms"]["H0"])), task, dest
    )


def bind(plan):
    proposal = idea.generate(ROOT, plan, False)
    request = proposal["request"]
    child = binary(ROOT, "child")
    if (
        request != read(ROOT / "child/reservation.json")
        or request["source"] != read(ROOT / "child/build.json")["source"]
        or child["sha256"] == plan["arms"]["H0"]["sha256"]
    ):
        raise ValueError("unbound candidate")
    return dict(
        plan,
        cli=plan["solver"],
        arms=dict(plan["arms"], child=child),
        proposal=fingerprint(proposal),
        candidate_build=digest(ROOT / "child/build.json"),
        cue=request["changes"][0]["edit"]["after"][len(idea.HEADER) : -2],
    )


def observe(plan, slot, out):
    task = next(t for t in plan["tasks"] if t["id"] == slot["task"])
    dest = (
        out / "trials" / campaign._key(slot["arm"], slot["task"], slot["repeat"]) / "0"
    )
    dest.mkdir(parents=True)
    write(dest / "reserved.json", slot)
    with transport.allowance(CALLS, TIMEOUT):
        row = transport.trial(plan, task, plan["arms"][slot["arm"]], dest)
    write(dest / "native.json", dict(row, **slot))
    return dict(row, **slot)


def evidence(plan, row, out):
    path = out / "trials" / campaign._key(row["arm"], row["task"], row["repeat"]) / "0"
    if read(path / "native.json") != row:
        raise ValueError("unmatched trial")
    activated = reviews = 0
    for i in range(row["calls"]):
        req = read(path / f"request-{i}.json")
        raw = read(path / f"cli-{i}.json")
        profile = cli_host.active_profile(req, plan["cli"]["repair_profile"])
        if profile != raw.get("repair_profile", "control"):
            raise ValueError("repair profile mismatch")
        reviews += profile == "review"
        exposed = plan["cue"] in req["prompt"]
        if exposed != (row["arm"] == "child" and "## Conversation\n" in req["prompt"]):
            raise ValueError("unexpected intervention")
        activated += exposed
    checks = completion.assess(row["task"], row, path, plan["image"])
    scored = completion.scored(row, checks)
    trace = list(map(json.loads, (path / "trace.jsonl").read_text().splitlines()))
    follow = []
    for j, step in enumerate(trace):
        if any(
            "[POST_EDIT_CHECK]" in x.get("content", "")
            for x in step.get("observations", [])
        ):
            follow.append(
                [t["name"] for t in trace[j + 1].get("tool_calls", [])]
                if j + 1 < len(trace)
                else []
            )
    return dict(
        **checks,
        status=scored["status"],
        passed=scored["passed"],
        **{
            k: row[k]
            for k in (
                "arm",
                "repeat",
                "task",
                "calls",
                "tokens",
                "seconds",
                "submission_digest",
            )
        },
        exposed=activated,
        compact_reviews=reviews,
        after_findings=follow,
        receipt=fingerprint(workers.files(path)),
    )


def scoped_review(rows, plan):
    tasks = plan["tasks"]
    targets = plan["target_families"]
    controls = {"H0": "baseline", "copy": "control"}
    data = []
    for row in rows:
        if row["passed"] is not row["verified_delivery"]:
            raise ValueError("inconsistent scoped grade")
        data.append(dict(row, arm=controls.get(row["arm"], "child")))
    tolerance = selection.noise(data, tasks, REPEATS, 0.05)
    results = {}
    for name, arm in controls.items():
        panels = []
        for repeat in range(REPEATS):
            sample = []
            for row in data:
                if row["repeat"] == repeat and row["arm"] in (arm, "child"):
                    alias = "child"
                    if row["arm"] == arm:
                        alias = "parent"
                    sample.append(dict(row, arm=alias, repeat=0))
            panels.append(stability.Panel.measured(sample, tasks, targets, 1))
        results[name] = stability.review(*panels, tolerance, 0.10)
    target_ids = {t["id"] for t in tasks if t["family"] in targets}
    exposed = all(
        any(
            r["arm"] == "child"
            and r["exposed"]
            and r["task"] in target_ids
            and r["repeat"] == i
            for r in rows
        )
        for i in range(REPEATS)
    )
    return dict(
        tolerance=tolerance,
        controls=results,
        scope="repeat diagnostic only, no fresh families",
        investigate=exposed and all(result["eligible"] for result in results.values()),
    )


def summarize(rows, plan=None):
    counts = {}
    for arm in ARMS:
        group = [r for r in rows if r["arm"] == arm]
        counts[arm] = dict(
            attempts=len(group),
            verified=sum(r["verified_delivery"] for r in group),
            raw_pass=sum(r["functional_grade"] == "pass" for r in group),
            wrong=sum(r["functional_grade"] == "fail" for r in group),
            missing=sum(r["functional_grade"] == "missing_edit" for r in group),
            held=sum(r["handoff"] != "answered" for r in group),
            reviews=sum(r["compact_reviews"] for r in group),
            tokens=sum(r["tokens"] for r in group),
            calls=sum(r["calls"] for r in group),
            median_seconds=median(r["seconds"] for r in group),
        )
    matches = {}
    for left, right in (("child", "H0"), ("child", "copy"), ("copy", "H0")):
        pair = Counter()
        for t in idea.TASKS:
            for i in range(REPEATS):
                trial = {
                    r["arm"]: r["verified_delivery"]
                    for r in rows
                    if r["task"] == t and r["repeat"] == i
                }
                if set(trial) != set(ARMS):
                    raise ValueError("incomplete matched comparison")
                pair[("tie", "gain", "loss")[int(trial[left]) - int(trial[right])]] += 1
        matches[left + "_vs_" + right] = dict(pair)
    c = counts["child"]
    signal = any(r["exposed"] for r in rows if r["arm"] == "child") and all(
        c["verified"] > counts[a]["verified"]
        and not matches["child_vs_" + a].get("loss")
        and all(
            c[k] <= counts[a][k]
            for k in ("wrong", "missing", "tokens", "median_seconds")
        )
        for a in ARMS[:2]
    )
    report = dict(
        counts=counts,
        matched=matches,
        quantitative_screen=signal,
        parent="H0",
        advance=False,
        production=False,
    )
    if plan and plan.get("target_families"):
        report["stability"] = scoped_review(rows, plan)
    return report


def run(plan, out, live):
    if not live and not (out / "result.json").is_file():
        raise ValueError("no completed round")
    if live and out.exists():
        raise ValueError("output already reserved")
    if live:
        if shutil.disk_usage(out.parent).free < 128 * 1024**2:
            raise ValueError("insufficient retained space")
        transport.connection(plan)
    with lineage.exclusive(out, plan) as journal:
        campaign.lock(out / "frozen.json", plan)
        rows = []
        for index, group in enumerate(plan["schedule"]):

            def dispatch():
                if not live or time.time() - journal.begin > WALL - TIMEOUT:
                    raise ValueError("no dispatch allowance")
                with ThreadPoolExecutor(max_workers=3) as executor:
                    raw = list(executor.map(lambda s: observe(plan, s, out), group))
                ids = transport.audit(plan, out, raw)
                return dict(
                    responses=ids,
                    result=raw,
                    costs=dict(
                        solver=dict(
                            trials=len(raw),
                            tokens=sum(r["tokens"] for r in raw),
                            calls=len(ids),
                            seconds=sum(r["seconds"] for r in raw),
                        )
                    ),
                )

            raw = journal.metered(
                f"group-{index}",
                group,
                "solver",
                BUDGET,
                dict(
                    tokens=len(group) * CAP, calls=len(group) * CALLS, trials=len(group)
                ),
                dispatch,
            )
            if not live:
                ids = transport.audit(plan, out, raw)
                if ids != journal.rows[journal.cursor - 1]["data"]["responses"]:
                    raise ValueError("response drift")
            batch = [evidence(plan, r, out) for r in raw]
            journal.once(f"checked-{index}", batch, lambda: batch)
            rows.extend(batch)
            if live:
                cli_study_progress = [
                    index + 1,
                    len(rows),
                    journal.usage["solver"]["tokens"],
                ]
                print(json.dumps(dict(progress=cli_study_progress)), flush=True)
        if len(rows) != N or time.time() - journal.begin > WALL and live:
            raise ValueError("incomplete or late")
        return journal.finish(
            dict(**summarize(rows, plan), rows=rows, plan=fingerprint(plan))
        )


def main(action, lock):
    if action == "freeze":
        info = json.load(sys.stdin)
        plan = manifest(**info)
        write(ROOT / "plan.json", plan)
        print(fingerprint(plan))
        return
    saved = read(ROOT / "plan.json")
    base = manifest(saved["cli"], saved["release"], saved["target_families"])
    if saved != base or fingerprint(base) != lock:
        raise ValueError("frozen inputs changed")
    if action == "controls":
        result = scripted(base, ROOT / "controls")
        write(ROOT / "controls.json", result)
        print(result)
        return
    if set(read(ROOT / "controls.json")) != {
        "saved",
        "missing",
        "duplicate",
        "malformed",
    }:
        raise ValueError("missing scripted controls")
    plan = bind(base)
    if action == "ready":
        child_plan = dict(plan, arms=dict(H0=plan["arms"]["child"]))
        result = scripted(child_plan, ROOT / "child-controls")
        write(ROOT / "ready.json", dict(plan=fingerprint(plan), controls=result))
        print(fingerprint(plan))
        return
    if action not in ("run", "audit") or read(ROOT / "ready.json")[
        "plan"
    ] != fingerprint(plan):
        raise ValueError("unbound build")
    result = run(plan, ROOT / "round", action == "run")
    print(
        json.dumps(dict(progress={k: v for k, v in result.items() if k != "rows"})),
        flush=True,
    )


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
