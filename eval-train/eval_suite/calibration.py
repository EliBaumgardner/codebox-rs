"""Discrimination before proposal generation. Only the controller sees these trials."""

from __future__ import annotations

from collections import defaultdict
import fcntl
import json
from math import comb
from pathlib import Path
import tempfile

from . import campaign, workers


def controls():
    """Known outcomes and artificial costs exercise the production ranker, never model scores."""
    tasks = [dict(id=str(i), family=str(i), split="val", protected=False) for i in range(4)]
    tasks.append(dict(id="4", family="4", split="retention", protected=True))
    plan = dict(
        tasks=tasks,
        arms={"baseline": {}, "probe": {}},
        repeats=1,
        token_cap=100,
        objective="quality",
        alpha=0.05,
    )

    def outcome(passes, cost, *, objective="quality", original="04"):
        rows = []
        for arm, solved, tokens in (("baseline", original, 60), ("probe", passes, cost)):
            for t in tasks:
                ok = t["id"] in solved
                rows.append(
                    dict(
                        arm=arm,
                        task=t["id"],
                        repeat=0,
                        passed=ok,
                        status="pass" if ok else "fail",
                        tokens=tokens,
                    )
                )
        report = campaign.report(dict(plan, objective=objective), rows)
        return campaign.select(report, objective) == "probe"

    return {
        "useful": outcome("014", 60),
        "efficient": outcome("04", 40, objective="tokens"),
        "no_op_rejected": not outcome("04", 60),
        "cheap_failure_rejected": not outcome("", 1, objective="tokens", original=""),
        "masked_loss_rejected": not outcome("1234", 40),
        "retention_loss_rejected": not outcome("0123", 40),
        "expensive_gain_rejected": not outcome("014", 61),
        "unknown_cost_rejected": not outcome("014", None),
        "local_gain": outcome("014", 120, objective="local_accuracy"),
        "local_tie_rejected": not outcome("04", 40, objective="local_accuracy"),
        "local_loss_rejected": not outcome("0123", 40, objective="local_accuracy"),
        "local_unknown_rejected": not outcome("014", None, objective="local_accuracy"),
    }


def design(plan):
    """One predeclared manual intervention, baseline and a randomized identical copy."""
    if not plan.get("image"):
        raise ValueError("calibration requires isolated workers")
    arms = plan["arms"]
    names = arms.keys() - {"milestone", "baseline"}
    if len(names) != 1:
        raise ValueError("declare exactly one manual candidate for calibration")
    base = arms["baseline"]
    probe = arms[next(iter(names))]
    if campaign.arm_signature(base) == campaign.arm_signature(probe):
        raise ValueError("manual candidate must differ from baseline")
    tasks = [t for t in plan["tasks"] if t["split"] in ("evolve", "retention")]
    if {t["split"] for t in tasks} != {"evolve", "retention"}:
        raise ValueError("calibration requires development and retention cases")
    if len(tasks) * 3 * plan["repeats"] > plan["max_trials"]:
        raise ValueError("insufficient calibration budget")
    return dict(
        plan, tasks=tasks, arms={"baseline": base, "control": base, "probe": probe}, retries=0
    )


def sign_limit(plan):
    return min(plan["alpha"], 0.05)


def preflight(panel):
    """Optimistic structural bound for a calibration panel, before any workers run."""
    dev = [t for t in panel["tasks"] if t["split"] == "evolve"]
    families = len({t["family"] for t in dev})
    # Accuracy needs one all-pass baseline task. That task alone cannot gain.
    # Its family can still gain if another task belongs to the same family.
    wins = min(families, len(dev) - int(panel["objective"] != "tokens"))
    best_tail = 0.5 ** wins
    reasons = []
    if panel["repeats"] < 3:
        reasons.append("need at least three attempts per task")
    if best_tail > sign_limit(panel):
        reasons.append("too few independent opportunities even with perfect gains")
    return dict(
        attempts=len(panel["tasks"]) * len(panel["arms"]) * panel["repeats"],
        development_tasks=len(dev),
        development_families=families,
        maximum_wins=wins,
        best_sign_tail=best_tail,
        sign_limit=sign_limit(panel),
        reasons=reasons,
    )


def assess(plan, report):
    """Conservative search readiness screen. Family is the independent unit."""
    reasons = []
    if plan["repeats"] < 3:
        reasons.append("need at least three attempts per task")
    if report["unknown_spend"] or any(
        r.get("problems") for group in report["comparisons"].values() for r in group.values()
    ):
        return reasons + ["incomplete paired evidence"], None
    probe, control = [report["comparisons"][name] for name in ("probe", "control")]
    dev = probe["baseline/evolve"]
    aa = control["baseline/evolve"]
    retention = probe["baseline/retention"]
    if not dev["eligible"]:
        reasons.append("manual candidate did not improve development within budget")
    if aa["eligible"]:
        reasons.append("identical harness would qualify on development")
    if any(
        r["losses"] or r["regressions"]
        or (plan["objective"] != "local_accuracy" and (r["tokens_delta"] > 0 or r["total_tokens_delta"] > 0))
        for r in probe.values()
    ):
        reasons.append("observed loss, violation or increased spend")
    if not any(
        t["baseline"]["all_pass"]
        and t["candidate"]["all_pass"]
        and control["baseline/retention"]["tasks"][name]["candidate"]["all_pass"]
        for name, t in retention["tasks"].items()
    ):
        reasons.append("no reproducibly solved retention task")
    if not dev["baseline"]["pass_at_1"]:
        reasons.append("development baseline at floor")
    if not any(t["baseline"]["all_pass"] for t in dev["tasks"].values()):
        reasons.append("no stable development success")
    metric = "solved"
    direction = 1
    if plan["objective"] == "tokens":
        metric = "tokens"
        direction = -1
    margins = defaultdict(int)
    for task in plan["tasks"]:
        if task["split"] != "evolve":
            continue
        name = task["id"]
        row = dev["tasks"][name]
        before = row["baseline"][metric]
        gain = direction * (row["candidate"][metric] - before)
        noise = abs(aa["tasks"][name]["candidate"][metric] - before)
        margins[task["family"]] += gain - noise
    # Compare each family with its own A/A deviation. Never inflate n with repeats.
    n = sum(v != 0 for v in margins.values())
    wins = sum(v > 0 for v in margins.values())
    tail = sum(comb(n, j) for j in range(wins, n + 1)) / 2**n
    if tail > sign_limit(plan):
        reasons.append("insufficient independent gains above A/A variation")
    return reasons, dict(wins=wins, non_tied_families=n, sign_tail=tail)


def headroom(plan, comparison):
    if comparison.get("problems") or plan["objective"] == "tokens":
        raise ValueError("planning requires complete accuracy measurements")
    margins = defaultdict(int)
    for task in plan["tasks"]:
        if task["split"] != "evolve":
            continue
        pair = comparison["tasks"][task["id"]]
        baseline = pair["baseline"]["solved"]
        deviation = abs(pair["candidate"]["solved"] - baseline)
        margins[task["family"]] += plan["repeats"] - baseline - deviation
    wins = sum(value > 0 for value in margins.values())
    losses = sum(value < 0 for value in margins.values())
    n = wins + losses
    tail = sum(comb(n, k) for k in range(wins, n + 1)) / 2**n
    return dict(maximum_margins=dict(margins), maximum_wins=wins, unavoidable_losses=losses,
                best_sign_tail=tail, attainable=tail <= sign_limit(plan))


def audit(plan, out):
    """Recheck wire usage and grade recorded submissions, including earlier turns."""
    corpus = []
    invalid = []
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for task in plan["tasks"]:
            original = workers.files(Path(task["folder"]) / "workspace")
            for arm in plan["arms"]:
                for i in range(plan["repeats"]):
                    key = campaign._key(arm, task["id"], i)
                    trial = out / "trials" / key / "0"
                    row = campaign.read(trial / "result.json")
                    if (
                        row["status"] not in {"pass", "fail", "missing_edit"}
                        or type(row["tokens"]) is not int
                        or row["tokens"] <= 0
                        or (plan["token_cap"] is not None and row["tokens"] > plan["token_cap"])
                        or row["passed"] is not (row["status"] == "pass")
                    ):
                        invalid.append(key)
                        continue
                    calls = [
                        json.loads(line)
                        for line in (trial / "usage.jsonl").read_text().splitlines()
                    ]
                    if (
                        not calls
                        or len(calls) != row["calls"]
                        or row.get("observed_tokens", row["tokens"]) != row["tokens"]
                        or any(
                            c["status_code"] != 200
                            or c["usage_observed"] is not True
                            or c["model"] != plan["model"]
                            or any(
                                type(c[field]) is not int or c[field] < 0
                                for field in ("provider_prompt_tokens", "provider_completion_tokens")
                            )
                            for c in calls
                        )
                        or sum(
                            c["provider_prompt_tokens"] + c["provider_completion_tokens"]
                            for c in calls
                        )
                        != row["tokens"]
                    ):
                        raise ValueError(f"invalid metering for {key}")
                    if plan.get("context_window"):
                        remaining = plan["token_cap"]
                        for call in calls:
                            prompt = call["provider_prompt_tokens"]
                            completion = call["provider_completion_tokens"]
                            room = plan["context_window"] - prompt
                            reserved = call.get("reserved_output_tokens")
                            if remaining is None:
                                requested = call.get("requested_output_tokens")
                                original_count = call.get("original_prompt_tokens")
                                omitted = call.get("omitted_messages")
                                if (plan["objective"] != "local_accuracy"
                                        or type(original_count) is not int or original_count < prompt
                                        or type(omitted) is not int or omitted < 0
                                        or (omitted == 0) != (original_count == prompt)
                                        or type(requested) is not int
                                        or not 0 < requested <= plan["context_window"]
                                        or reserved != min(room, requested)
                                        or call.get("reasoning_effort") not in (plan["reasoning_effort"], "none")):
                                    raise ValueError(f"invalid local generation settings for {key}")
                            else:
                                room = min(room, remaining - prompt, plan["max_output_tokens"])
                                remaining -= prompt + completion
                            if (call.get("counted_prompt_tokens") != prompt
                                    or type(reserved) is not int
                                    or not 0 < reserved <= room
                                    or completion > reserved):
                                raise ValueError(f"invalid request reservation for {key}")
                    checks = []
                    commands = [*task.get("checkpoints", []), task["test_command"]]
                    for index, command in enumerate(commands, 1):
                        folder = trial if index == len(commands) else trial / f"turn-{index}"
                        tree = folder / "submission"
                        if not tree.is_dir():
                            break
                        dest = root / key / str(index)
                        status, _ = workers.verify(
                            plan, dict(task, test_command=command), tree, original, dest
                        )
                        # Historical workers labelled unchanged snapshots "fail".
                        # Only accept this conversion when a fresh diff confirms it.
                        if status == "missing_edit" and row["status"] == "fail" and row.get("edits") == []:
                            status = "fail"
                        checks.append(status)
                        if status != "pass":
                            break
                    if (
                        not checks
                        or checks != row.get("checks")
                        or checks[-1] != row["status"]
                        or (row["passed"] and len(checks) != len(commands))
                    ):
                        invalid.append(key)
                    elif task["protected"] and row["passed"]:
                        corpus.append(
                            dict(
                                trial=key,
                                fixture=task["sha256"],
                                arm=plan["arms"][arm]["sha256"],
                                submission=campaign.fingerprint(
                                    workers.files(trial / "submission")
                                ),
                                tokens=row["tokens"],
                            )
                        )
    return corpus, invalid


def calibrate(plan, out, *, replay=False):
    panel = design(plan)
    if not replay and panel["objective"] == "local_accuracy":
        check = preflight(panel)
        if check["reasons"]:
            return dict(ready=False, preflight=check, reasons=check["reasons"])
    synthetic = controls()
    if not all(synthetic.values()):
        raise ValueError("known candidate discrimination failed")
    if replay and not (out / "readiness.json").is_file():
        raise ValueError("missing calibration evidence")
    out.mkdir(mode=0o700, parents=True, exist_ok=True)
    with (out / "controller.lock").open("a") as guard:
        fcntl.flock(guard, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if replay:
            if campaign.read(out / "plan.json") != panel:
                raise ValueError("calibration plan changed")
            with tempfile.TemporaryDirectory() as tmp:
                for task in panel["tasks"]:
                    workers.qualify(panel, task, Path(tmp))
        report = campaign.execute(panel, out, replay=replay)
        if report != campaign.read(out / "report.json"):
            raise ValueError("calibration report mismatch")
        reasons, signal = assess(panel, report)
        corpus, invalid = audit(panel, out)
        if invalid:
            reasons.append("unverified trials or invalid outcomes")
        receipt = dict(
            ready=not reasons,
            reasons=reasons,
            run=report["run"],
            controls=synthetic,
            signal=signal,
            invalid=invalid,
            report_sha256=campaign.fingerprint(report),
            corpus_sha256=campaign.fingerprint(corpus),
            retention_passes=len(corpus),
        )
        if replay:
            if receipt != campaign.read(out / "readiness.json") or corpus != campaign.read(
                out / "positives.json"
            ):
                raise ValueError("calibration evidence changed")
        else:
            campaign.write(out / "positives.json", corpus)
            campaign.write(out / "readiness.json", receipt)
        return receipt


def require_ready(plan, out):
    if out is None:
        raise ValueError("run calibrate and provide --calibration before optimization")
    receipt = calibrate(plan, out.resolve(), replay=True)
    if not receipt["ready"]:
        raise ValueError("optimization blocked: " + ", ".join(receipt["reasons"]))
    return receipt["run"]
