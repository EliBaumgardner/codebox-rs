"""Root evidence is independent of candidate acceptance and release review."""

from pathlib import Path
import json
import shutil
import tempfile
import time
from eval_suite import campaign, workers
from luna import cli_study
from promotion.common import read, write, files, fingerprint
from . import transport, selection


def controls(plan, task, out):
    """Isolated, scripted native calls. Never used to estimate live cost or variation."""
    binary = plan["arms"]["baseline"]
    folder = Path(task["folder"])
    name = task["editable"][0]
    outcomes = {}
    for kind, expected in (
        ("saved", "pass"),
        ("malformed", "fail"),
        ("missing", "missing_edit"),
        ("duplicate", "missing_edit"),
    ):
        dest = out / kind
        dest.mkdir(parents=True)
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            tree = work / "project"
            shutil.copytree(folder / "workspace", tree)
            before = workers.files(tree)
            actions = [[dict(name="read", arguments=dict(path=name))]]
            if kind == "duplicate":
                actions += actions[:]
            if kind == "malformed":
                actions.append(
                    [
                        dict(
                            name="write",
                            arguments=dict(
                                path=name,
                                content=(tree / name).read_text() + "\nint broken( {",
                            ),
                        )
                    ]
                )
            if kind == "saved":
                actions.append(
                    [
                        dict(
                            name="write",
                            arguments=dict(
                                path=n, content=(folder / "solution" / n).read_text()
                            ),
                        )
                        for n in task["editable"]
                    ]
                )

            def reply(request):
                calls = actions.pop(0) if actions else []
                return dict(
                    answer=json.dumps(
                        dict(
                            text="Inspect the source." if calls else "Finished.",
                            tool_calls=calls,
                        )
                    )
                )

            cli_study.codebox(
                dict(plan, binary=binary),
                work,
                "Read the file and apply the requested repair.",
                reply,
                time.monotonic() + plan["timeout"],
                dest,
            )
            if (
                kind == "malformed"
                and "[SYNTAX]" not in (dest / "trace.jsonl").read_text()
            ):
                raise ValueError("missing native syntax finding")
            grade, _ = workers.verify(plan, task, tree, before, dest)
            output = read(dest / "output.jsonl")
            savings = output.get("read_savings") or {}
            if (
                grade != expected
                or actions
                or savings.get("references", 0) != int(kind == "duplicate")
                or (kind == "duplicate" and not savings.get("bytes_removed"))
            ):
                raise ValueError(f"native control {kind} failed: {grade}, {savings}")
            outcomes[kind] = dict(grade=grade, savings=savings)
    return outcomes


def derive(plan, rows, ids, limits):
    k = plan["repeats"]
    active = [t for t in plan["tasks"] if not t["protected"]]
    protected = [t for t in plan["tasks"] if t["protected"]]
    changes = selection.contrasts(rows, "baseline", "control", plan["tasks"], k)
    if (
        not protected
        or not active
        or len(rows) != 2 * k * len(changes)
        or len(ids) != len(set(ids))
        or len(ids) != sum(r["calls"] for r in rows)
        or len(ids) < len(rows)
        or any(not isinstance(x, str) or not x for x in ids)
        or any(r.get("over_reference") or r.get("hard_failure") for r in rows)
    ):
        raise ValueError("unsettled root receipts")
    usage = dict(
        tokens=sum(r["tokens"] for r in rows),
        seconds=sum(r["seconds"] for r in rows),
        trials=len(rows),
        calls=len(ids),
    )
    if any(not 0 < usage[key] <= limits[key] for key in usage):
        raise ValueError("invalid root spend")
    anchors = {t["id"] for t in protected}
    if any(not r["passed"] for r in rows if r["task"] in anchors):
        raise ValueError("unstable protection")
    rates = {}
    for arm in ("baseline", "control"):
        rates[arm] = sum(
            r["passed"] for r in rows if r["task"] not in anchors and r["arm"] == arm
        ) / (k * len(active))
        if not 0 < rates[arm] < 1:
            raise ValueError("insufficient root headroom")
    delta = selection.contrasts(rows, "baseline", "control", active, k)
    tolerance = selection.noise(rows, active, k, plan["alpha"])
    if abs(sum(delta)) > tolerance * k * len(active) + 1e-10:
        raise ValueError("unchanged controls show drift")
    return dict(
        rates=rates,
        baseline=rates["baseline"],
        tolerance=tolerance,
        responses=sorted(ids),
        usage=usage,
    )


def check(study, *, collect=False):
    p = study["plan"]
    out = Path(study["root_check"])
    tasks = [t for t in p["tasks"] if t["split"] != "val"]
    limits = study["config"]["budgets"]["root"]
    arms = dict.fromkeys(("baseline", "control"), p["arms"]["baseline"])
    plan = dict(p, arms=arms, tasks=tasks, max_trials=2 * p["repeats"] * len(tasks))
    record = out / "root-check.json"
    if not record.exists():
        if not collect or out.exists():
            raise ValueError("missing or interrupted root check")
        out.mkdir(mode=0o700, parents=True)
        write(out / "reservation.json", dict(plan=fingerprint(plan), limits=limits))
        tested = controls(
            plan, next(t for t in tasks if not t["protected"]), out / "controls"
        )
        write(out / "controls.json", tested)
        with transport.allowance(limits["calls"], limits["seconds"]):
            campaign._run(plan, out / "unchanged")
    reservation = read(out / "reservation.json")
    if reservation["plan"] != fingerprint(plan):
        raise ValueError("changed root reservation")
    rows = campaign._run(plan, out / "unchanged", replay=True)
    ids = [
        json.loads(line)["response_id"]
        for path in (out / "unchanged").glob("trials/*/0/usage.jsonl")
        for line in path.read_text().splitlines()
    ]
    data = derive(plan, rows, ids, limits)
    data.update(
        version=2,
        source=study["config"]["source_digest"],
        binary=arms["control"]["sha256"],
        snapshot=fingerprint(study["snapshot"]),
        provider_revision="opaque",
        model=p["model"],
        effort=p["reasoning_effort"],
        cli=p["cli"],
        worker=p["image"],
        grader=p["evaluator"],
        transport=p["transport_digest"],
        flags=["--deduplicate-reads"],
        workload=fingerprint(tasks),
        reservation=fingerprint(reservation),
        plan=fingerprint(plan),
        controls=read(out / "controls.json"),
        artifacts=fingerprint(files(out / "controls")),
    )
    campaign.lock(record, data)
    return data
