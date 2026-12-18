"""Controller-owned, resumable paired trials. No candidate imports or promotion hooks."""

from __future__ import annotations

import fcntl
import hashlib
import json
import os
from pathlib import Path
import random
import re
import subprocess
import tempfile
from urllib.parse import urlparse

from . import workers
from .comparison import compare, edit_counts


def fingerprint(data):
    return hashlib.sha256(json.dumps(data, sort_keys=True, allow_nan=False).encode()).hexdigest()


def write(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, mode="w", delete=False) as f:
        json.dump(data, f, indent=2, sort_keys=True, allow_nan=False)
        f.write("\n")
        f.flush()
        os.fsync(f.fileno())
    os.replace(f.name, path)


def read(path):
    return json.loads(path.read_text())


def lock(path, expected):
    if path.exists():
        if read(path) != expected:
            raise ValueError(f"{path}: inputs changed, use a new campaign")
    else:
        write(path, expected)


def identity():
    suite = Path(__file__).resolve().parent
    return fingerprint(
        {
            p.name: workers.digest(p)
            for p in [
                *suite.glob("*.py"),
                suite.parent / "rrsi_loop.py",
                suite.parent / "gepa_optimize.py",
                suite.parent / "run_eval.py",
                suite.parent / "uv.lock",
            ]
        }
    )


def _arm(root, spec):
    arm = {}
    if set(spec) - {"binary", *workers.ARM_OPTIONS}:
        raise ValueError("unknown arm input")
    for key in ("binary", *workers.ARM_OPTIONS):
        if key != "binary" and not spec.get(key):
            continue
        path = (root / spec[key]).resolve(strict=True)
        if key == "binary" and not os.access(path, os.X_OK):
            raise ValueError(f"binary is not executable: {path}")
        arm[key] = str(path)
        arm["sha256" if key == "binary" else key + "_sha256"] = workers.digest(path)
    return arm


def arm_signature(arm):
    return (arm["sha256"], *(arm.get(k + "_sha256") for k in workers.ARM_OPTIONS))


def load_tasks(root, specs, *, sealed=False):
    tasks = []
    names, families, seen = set(), {}, set()
    for spec in specs:
        folder = (root / spec["folder"]).resolve(strict=True)
        meta = read(folder / "task.json")
        if "editable" in spec:
            paths = spec["editable"]
            if (not isinstance(paths, list) or not paths or len(set(paths)) != len(paths)
                or any(not re.fullmatch(r"[\w-]+\.(cpp|hpp)", path)
                       or not (folder / "workspace" / path).is_file()
                       or path in meta.get("forbidden_modified_paths", []) for path in paths)
                or meta.get("editable", paths) != paths):
                raise ValueError("invalid editable paths")
            meta["editable"] = paths
        name, split = meta["task_id"], meta["split"]
        if not re.fullmatch("[a-zA-Z0-9_-]+", name) or name in names:
            raise ValueError("invalid or duplicate task ID")
        names.add(name)
        allowed = {"heldout"} if sealed else {"evolve", "val", "retention"}
        if split not in allowed or meta["language"] != "cpp":
            raise ValueError(f"{name}: wrong split or language")
        family = spec["family"]
        if (
            not isinstance(family, str)
            or not family.strip()
            or families.setdefault(family, split) != split
        ):
            raise ValueError("related tasks must stay in one split")
        if sealed and folder.is_relative_to(Path(__file__).resolve().parents[2]):
            raise ValueError("sealed cases must be outside the harness checkout")
        if meta.get("permission_mode", "workspace_write") != "workspace_write":
            raise ValueError("coding campaigns require writable C++ fixtures")
        for sub in ("hidden", "workspace", "solution"):
            if not (folder / sub).is_dir() or not workers.files(folder / sub):
                raise ValueError(f"{name}: missing {sub}")
        if not isinstance(meta.get("followups", []), list):
            raise ValueError("followups must be a list")
        prompts = [meta["prompt"], *meta.get("followups", [])]
        if not all(isinstance(p, str) and p.strip() for p in prompts) or not meta["test_command"]:
            raise ValueError("empty task")
        checks = meta.get("checkpoints", [])
        if (
            not isinstance(checks, list)
            or len(checks) != len(prompts) - 1
            or not all(isinstance(c, str) and c.strip() for c in checks)
        ):
            raise ValueError("provide one checkpoint command before each followup")
        case = fingerprint(workers.files(folder / "workspace"))
        if case in seen:
            raise ValueError("duplicate starting state and prompts")
        seen.add(case)
        tasks.append(
            dict(
                meta,
                id=name,
                family=family,
                folder=str(folder),
                prompts=prompts,
                protected=split == "retention",
                sha256=fingerprint(workers.files(folder)),
                case=case,
            )
        )
    if not tasks:
        raise ValueError("empty task panel")
    return tasks


def plan_from(path, *, baseline_only=False, rrsi_root=False):
    config = read(path)
    root = path.resolve().parent
    allowed = {
        "model",
        "endpoint",
        "image",
        "arms",
        "tasks",
        "repeats",
        "timeout",
        "token_cap",
        "max_trials",
        "seed",
        "alpha",
        "objective",
        "retries",
        "revision",
        "reasoning_effort",
        "max_output_tokens",
        "reply_reserve",
        "context_window",
        "shell_timeout",
        "transport",
        "legacy_milestone",
        "cli",
    }
    if set(config) - allowed:
        raise ValueError(f"unexpected plan fields {set(config) - allowed}")
    if config.get("reasoning_effort") not in (None, "none", "low", "medium", "high", "xhigh"):
        raise ValueError("unsupported reasoning_effort")
    local = config.get("objective") == "local_accuracy"
    if local:
        window = config.get("context_window")
        reserve = config.get("reply_reserve")
        if os.getenv("CODEBOX_EVAL_DESKTOP") != "1" or not config.get("image") or config.get("model") != "coder":
            raise ValueError("local_accuracy requires the isolated desktop coder")
        if type(window) is not int or type(reserve) is not int or not 0 < reserve < window:
            raise ValueError("reply_reserve must fit the context_window")
        if config.get("token_cap") is not None or "max_output_tokens" in config or config.get("retries", 0):
            raise ValueError("local_accuracy requires uncapped generation and no retries")
        config["token_cap"] = None
        if not config.get("reasoning_effort"):
            config["reasoning_effort"] = "xhigh"
    elif "reply_reserve" in config:
        raise ValueError("reply_reserve requires local_accuracy")
    elif type(config.get("token_cap")) is not int or config["token_cap"] <= 0:
        raise ValueError("invalid token_cap")
    for key in ("repeats", "timeout", "max_trials"):
        if type(config[key]) is not int or config[key] <= 0:
            raise ValueError(f"invalid {key}")
    if "shell_timeout" in config and (
        type(config["shell_timeout"]) is not int
        or not 0 < config["shell_timeout"] < config["timeout"]
    ):
        raise ValueError("shell_timeout must be positive and shorter than the worker timeout")
    if "max_output_tokens" in config and (
        type(config["max_output_tokens"]) is not int
        or not 0 < config["max_output_tokens"] <= config["token_cap"]
    ):
        raise ValueError("invalid max_output_tokens")
    if not local and ("context_window" in config or os.getenv("CODEBOX_EVAL_DESKTOP") == "1"):
        window = config.get("context_window")
        if type(window) is not int or not 0 < (config.get("max_output_tokens") or 0) < window:
            raise ValueError("desktop plans require max_output_tokens below context_window")
    config.setdefault("seed", 0)
    config.setdefault("retries", 0)
    if type(config["retries"]) is not int or config["retries"] < 0:
        raise ValueError("invalid retries")
    if config["objective"] not in ("quality", "tokens", "local_accuracy") or not 0 < config["alpha"] < 1:
        raise ValueError("invalid objective or alpha")
    native = config.get("transport")=="rrsi-cli"
    if "transport" in config or "cli" in config or "legacy_milestone" in config:
        if type(config.get("legacy_milestone",False)) is not bool:
            raise ValueError("invalid milestone setting")
        if (not native or config["model"]!="gpt-6-luna" or config["reasoning_effort"]!="low"
                or config["objective"]!="quality" or config["retries"] or not config["image"]
                or config["token_cap"]>200000 or config["timeout"]>240
                or config["revision"]!="gpt-6-luna" or not config.get("cli")
                or set(config["cli"])!={"version","host_sha256","cli_sha256"}
                or any(set(a)!={"binary"} for a in config["arms"].values())):
            raise ValueError("invalid native study configuration")
        if config.get("endpoint"): raise ValueError("CLI uses the frozen broker")
        config["endpoint"]=None
    url = urlparse(config["endpoint"] or "")
    if not native and (
        url.scheme not in {"http", "https"}
        or url.username
        or url.password
        or url.query
        or not url.hostname
    ):
        raise ValueError("use a dedicated inference endpoint without embedded credentials")
    if not config["model"] or not config["revision"]:
        raise ValueError("pin a model and revision")
    if "image" not in config or (config["image"] is not None and not config["image"]):
        raise ValueError("specify a worker image or explicit null for trusted native development")
    if config.get("image"):
        config["image"] = subprocess.check_output(
            ["docker", "image", "inspect", "--format", "{{.Id}}", config["image"]], text=True
        ).strip()
    arms = config["arms"]
    if rrsi_root:
        if (not native or baseline_only or set(arms) not in ({"baseline"}, {"baseline","milestone"})
                or (config.get("legacy_milestone") and "milestone" not in arms)):
            raise ValueError("expected a native root and optional separate milestone")
    elif baseline_only:
        if set(arms) != {"baseline"} or not config["image"] or config["retries"]:
            raise ValueError("baseline requires one isolated incumbent and no retries")
    elif "baseline" not in arms or not arms.keys() - {"baseline", "milestone"}:
        raise ValueError("expected baseline and at least one candidate")
    if any(not re.fullmatch("[a-zA-Z0-9_-]+", a) for a in arms):
        raise ValueError("invalid arm name")
    config["arms"] = {a: _arm(root, spec) for a, spec in arms.items()}
    if rrsi_root and len({arm["sha256"] for arm in config["arms"].values()}) != len(arms):
        raise ValueError("milestone duplicates root")
    config["tasks"] = load_tasks(root, config["tasks"])
    if baseline_only and any(t["split"] == "val" for t in config["tasks"]):
        raise ValueError("baseline diagnostics exclude validation")
    if len({len(t["prompts"]) > 1 for t in config["tasks"]}) != 1:
        raise ValueError("separate session and single-turn campaigns")
    if config["repeats"] * len(config["tasks"]) * len(arms) > config["max_trials"]:
        raise ValueError("budget cannot cover the complete paired design")
    if native:
        from rrsi.transport import version
        config["transport_digest"]=version()
        config["delivery"] = "state-aware"
        if rrsi_root:
            config["scoring"] = "verified-delivery-v1"
        if any(len(t["prompts"])!=1 or not t.get("editable") for t in config["tasks"]):
            raise ValueError("CLI needs one explicit repair per task")
    return dict(config, evaluator=identity())


def _key(arm, task, repeat):
    return f"{task}.{repeat}.{arm}"


def _interrupted_usage(dest):
    """Recover only complete provider counts. An interrupted total is always unknown."""
    path = dest / "usage.jsonl"
    total = 0
    if path.is_file():
        for line in path.read_bytes().splitlines():
            try:
                record = json.loads(line)
            except (UnicodeError, ValueError):
                continue
            if not isinstance(record, dict) or record.get("usage_observed") is not True:
                continue
            counts = record.get("provider_prompt_tokens"), record.get("provider_completion_tokens")
            if all(type(n) is int and n >= 0 for n in counts):
                total += sum(counts)
    return total


def _run(plan, out, *, replay=False):
    """One immutable plan per directory. A reservation precedes every invocation."""
    lock(out / "plan.json", plan)
    run_id = fingerprint(plan)
    rng = random.Random(plan["seed"])
    jobs = [(task, i) for task in plan["tasks"] for i in range(plan["repeats"])]
    rng.shuffle(jobs)
    for task in plan["tasks"]:
        folder = out / "controls" / task["id"]
        if replay and not (folder / "valid.json").exists():
            raise ValueError("missing task qualification")
        if (folder / "valid.json").exists():
            lock(folder / "valid.json", {"task": task["sha256"]})
        else:
            folder.mkdir(parents=True, exist_ok=True)
            workers.qualify(plan, task, folder)
            write(folder / "valid.json", {"task": task["sha256"]})
    reserved = len(list(out.glob("trials/*/*/reserved.json")))
    rows = []
    order = {}
    for task, i in jobs:
        arms = sorted(plan["arms"])
        rng.shuffle(arms)
        if plan.get("transport") == "rrsi-cli":
            # One independently shuffled order per family. Balance order over repeats.
            initial = order.setdefault(task["family"], arms)
            start = i % len(initial)
            arms = initial[start:] + initial[:start]
        for arm in arms:
            name = task["id"]
            key = _key(arm, name, i)
            folder = out / "trials" / key
            expected = dict(run=run_id, arm=arm, task=name, repeat=i)
            spent = 0
            for attempt in range(plan["retries"] + 1):
                dest = folder / str(attempt)
                reservation = dest / "reserved.json"
                result = dest / "result.json"
                if replay and (not result.exists() or not reservation.exists()):
                    raise ValueError("selection evidence missing")
                if result.exists() and not reservation.exists():
                    raise ValueError("orphaned result")
                if reservation.exists():
                    lock(reservation, expected)
                    if not result.exists():
                        write(
                            result,
                            dict(
                                expected,
                                status="interrupted",
                                tokens=None,
                                passed=False,
                                observed_tokens=_interrupted_usage(dest),
                            ),
                        )
                else:
                    if reserved >= plan["max_trials"]:
                        break
                    if fingerprint(workers.files(Path(task["folder"]))) != task["sha256"]:
                        raise ValueError("fixture changed during campaign")
                    write(reservation, expected)
                    reserved += 1
                    if plan.get("transport") == "rrsi-cli":
                        from rrsi.transport import trial
                        measurement = trial(plan, task, plan["arms"][arm], dest)
                    else:
                        measurement = workers.trial(plan, task, plan["arms"][arm], dest)
                    write(result, dict(measurement, **expected))
                row = read(result)
                if not expected.items() <= row.items():
                    raise ValueError("trial does not match reservation")
                if row["status"] not in {"interrupted", "invalid"} or attempt == plan["retries"]:
                    if row["tokens"] is not None:
                        row["tokens"] += spent
                    rows.append(row)
                    if plan.get("stop_on_invalid") and row["status"] not in {"pass", "fail", "missing_edit"}:
                        raise ValueError(f"unusable planning trial {key}: {row['status']}")
                    break
                spent += row.get("observed_tokens", row["tokens"]) or 0
    if len(list(out.glob("trials/*/*/result.json"))) != reserved or reserved > plan["max_trials"]:
        raise ValueError("trial budget or reservation mismatch")
    if plan.get("transport") == "rrsi-cli":
        from rrsi.transport import audit
        audit(plan, out, rows)
        if plan.get("scoring") == "verified-delivery-v1":
            from rrsi.transport import verified_rows

            return verified_rows(plan, out, rows)
    return rows


def report(plan, rows):
    by_arm = {}
    controls = sorted(plan["arms"].keys() & {"baseline", "milestone"})
    panels = sorted({t["split"] for t in plan["tasks"]})
    candidates = sorted(plan["arms"].keys() - set(controls))
    for candidate in candidates:
        comparisons = {}
        for control in controls:
            for split in panels:
                tasks = [t for t in plan["tasks"] if t["split"] == split]
                names = {t["id"] for t in tasks}
                selected = [
                    r for r in rows if r["arm"] in (control, candidate) and r["task"] in names
                ]
                comparisons[f"{control}/{split}"] = compare(
                    tasks,
                    selected,
                    baseline=control,
                    candidate=candidate,
                    repeats=plan["repeats"],
                    token_cap=plan["token_cap"],
                    objective=plan["objective"],
                    alpha=plan["alpha"] / (len(controls) * len(panels) * len(candidates)),
                )
        by_arm[candidate] = comparisons
    return by_arm


def select(reports, objective):
    qualified = []
    for arm, results in reports.items():
        val = results.get("baseline/val")
        if not val or not val["eligible"]:
            continue
        if any(
            r.get("problems")
            or r["regressions"]
            or r["losses"]
            or (objective != "local_accuracy" and (r["tokens_delta"] > 0 or r["total_tokens_delta"] > 0))
            for r in results.values()
        ):
            continue
        rank = (-val["delta"], val["tokens_delta"])
        if objective == "local_accuracy":
            rank = (-val["delta"],)
        elif objective == "tokens":
            rank = rank[::-1]
        qualified.append((rank, arm))
    return min(qualified)[1] if qualified else None


def execute(plan, out, *, replay=False):
    rows = _run(plan, out, replay=replay)
    comparisons = report(plan, rows)
    attempts = [read(p) for p in out.glob("trials/*/*/result.json")]

    def signature(arm):
        return arm_signature(plan["arms"][arm])

    winner = select(
        {a: r for a, r in comparisons.items() if signature(a) != signature("baseline")},
        plan["objective"],
    )
    unknown = sum(a["tokens"] is None for a in attempts)
    incomplete = unknown or any(a["status"] in {"limit", "violation"} for a in attempts)
    if incomplete:
        winner = None
    summary = {
        "run": fingerprint(plan),
        "attempts": len(attempts),
        "edit_outcomes": {
            arm: edit_counts([r for r in attempts if r["arm"] == arm]) for arm in plan["arms"]
        },
        "observed_spend": sum(a.get("observed_tokens", a["tokens"]) or 0 for a in attempts),
        "unknown_spend": unknown,
        "comparisons": comparisons,
        "selected": winner,
        "rollback": plan["arms"]["baseline"],
        "retention_unresolved": plan.get("retention_unresolved", False)
        or bool(winner and any(r.get("protected_uncertain") for r in comparisons[winner].values())),
        "release": "retain",
    }
    if {t["split"] for t in plan["tasks"]} == {"heldout"}:
        result = next(iter(comparisons.values()))
        if (
            not plan.get("retention_unresolved")
            and not incomplete
            and all(r["decision"] == "improved" and not r["losses"] for r in result.values())
        ):
            summary["release"] = "recommend_review"
    if not replay:
        write(out / "report.json", summary)
    return summary


def run_campaign(path, out, sealed=None):
    out = out.resolve()
    out.mkdir(parents=True, exist_ok=True, mode=0o700)
    with (out / "controller.lock").open("a") as guard:
        fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
        plan = plan_from(path)
        if sealed is None:
            return execute(plan, out)
        if not (out / "report.json").is_file() or not (out / "plan.json").is_file():
            raise ValueError("missing selection run")
        lock(out / "plan.json", plan)
        report_data = read(out / "report.json")
        winner = report_data["selected"]
        if not winner or report_data["run"] != fingerprint(plan):
            raise ValueError("confirmation requires a locked validation winner")
        if execute(plan, out, replay=True) != report_data:
            raise ValueError("selection report does not match recorded results")
        if not plan.get("image") or "milestone" not in plan["arms"] or plan["repeats"] < 3:
            raise ValueError(
                "confirmation requires isolated workers, a milestone and repeated trials"
            )
        if not any(t["protected"] for t in plan["tasks"]):
            raise ValueError("missing retention panel")
        uncertain = any(
            r.get("protected_uncertain") for r in report_data["comparisons"][winner].values()
        )
        lock(out / "winner.json", {"selected": winner, "run": report_data["run"]})
        sealed = sealed.resolve()
        if sealed.is_relative_to(Path(__file__).resolve().parents[2]) or sealed.is_relative_to(out):
            raise ValueError("store private batches outside the checkout and selection directory")
        manifest = read(sealed)
        if manifest.get("selection") != fingerprint(plan):
            raise ValueError("private batch must pin the selection run digest")
        tasks = load_tasks(sealed.parent, manifest["tasks"], sealed=True)
        if any((len(t["prompts"]) > 1) != (len(plan["tasks"][0]["prompts"]) > 1) for t in tasks):
            raise ValueError("confirmation must use the same session path")
        for field in ("id", "case", "family"):
            if {t[field] for t in tasks} & {t[field] for t in plan["tasks"]}:
                raise ValueError(f"confirmation overlap: {field}")
        final = dict(
            plan, tasks=tasks, arms={a: plan["arms"][a] for a in ("baseline", "milestone", winner)}
        )
        if len(tasks) * len(final["arms"]) * final["repeats"] > final["max_trials"]:
            raise ValueError("confirmation exceeds trial budget")
        final["selection"] = fingerprint(plan)
        lock(out / "confirmation-batch.json", {"plan": fingerprint(final)})
        # Bind every case to a single release campaign, including after a failed confirmation.
        registry = sealed.parent / ".consumed"
        registry.mkdir(exist_ok=True, mode=0o700)
        with (registry / "lock").open("a") as ticket:
            fcntl.flock(ticket, fcntl.LOCK_EX)
            for t in tasks:
                lock(registry / t["case"], {"plan": fingerprint(final), "output": str(out)})
        final["retention_unresolved"] = uncertain
        private = sealed.parent / ".reports" / fingerprint(final)
        private.mkdir(parents=True, exist_ok=True, mode=0o700)
        summary = execute(final, private)
        # Keep task details, transcripts and selection feedback in the private store.
        return {
            "run": summary["run"],
            "release": summary["release"],
            "attempts": summary["attempts"],
            "comparisons": {},
            "incomplete": any(
                r.get("problems") for arm in summary["comparisons"].values() for r in arm.values()
            ),
        }
