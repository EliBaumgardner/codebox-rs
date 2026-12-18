"""Summarize only audited, matched data. A report can never qualify a candidate."""

import json
from collections import Counter
from math import comb
from pathlib import Path
from random import Random
from statistics import mean

from eval_suite import calibration, campaign, workers
from .protocol import AREAS, ARMS

GRADES = {"pass", "fail", "missing_edit"}


def _audit(plan, task, slot, dest, seen):
    row = campaign.read(dest / "result.json")
    if campaign.read(dest / "reservation.json") != slot or any(
        row[k] != v for k, v in slot.items()
    ):
        raise ValueError("slot mismatch")
    if row["status"] not in GRADES:
        return row
    if row["passed"] is not (row["status"] == "pass") or row["revision"] != plan["revision"]:
        raise ValueError("verdict or model changed")
    records = [json.loads(s) for s in (dest / "usage.jsonl").read_text().splitlines()]
    if not records or len(records) != row["calls"] or (slot["arm"] == "B" and len(records) != 1):
        raise ValueError("invalid usage length")
    total = 0
    for r in records:
        key = r["response_id"]
        if (
            not key
            or key in seen
            or r["model"] != row["revision"]
            or r["reasoning_effort"] != "low"
            or not r["usage_observed"]
            or r["status_code"] != 200
        ):
            raise ValueError("usage not unique and matched")
        seen.add(key)
        counts = (r["provider_prompt_tokens"], r["provider_completion_tokens"])
        if any(type(n) is not int or n < 0 for n in counts):
            raise ValueError("invalid token count")
        total += sum(counts)
    if (
        total != row["tokens"]
        or total != row["observed_tokens"]
        or total <= 0
        or (plan["token_cap"] is not None and total > plan["token_cap"])
    ):
        raise ValueError("token ledger mismatch")
    if row["status"] in ("pass", "fail") and not all(
        (dest / name).is_file() for name in ("verifier.log", "regrade.log")
    ):
        raise ValueError("missing grading evidence")
    if plan.get("transport") == "codex-cli":
        from .cli_study import usage

        state_aware = plan.get("delivery") == "state-aware" and slot["arm"] not in ("B", "old") and not plan.get("paired_protocol")
        correction = False
        if state_aware:
            from paired import delivery
            tree = Path(task["folder"]) / "workspace"
            original = {n: (tree / n).read_text() for n in workers.files(tree)}
        for i, record in enumerate(records):
            raw = campaign.read(dest / f"cli-{i}.json")
            if state_aware:
                req = campaign.read(dest / f"request-{i}.json")
                if campaign.fingerprint(req) != record["request_digest"]:
                    raise ValueError("changed CLI request")
                correction = delivery.audit_step(task, original, req, raw, i, correction)
            if raw["exit"] or any(record[k] != v for k, v in usage(raw).items()):
                raise ValueError("CLI accounting mismatch")
        if correction and total < (plan["token_cap"] or 200000):
            raise ValueError("missing empty-action clarification")
        if slot["arm"] != "B" and not (dest / "trace.jsonl").is_file():
            raise ValueError("missing CodeBox trace")
    elif slot["arm"] != "B":
        entries = (json.loads(line) for line in (dest / "trace.jsonl").read_text().splitlines())
        if total != sum(
            e["usage"]["prompt_tokens"] + e["usage"]["completion_tokens"]
            for e in entries
            if e.get("usage")
        ):
            raise ValueError("trace ledger mismatch")
    tree = dest / "submission"
    changes = workers.changed(
        workers.files(Path(task["folder"]) / "workspace"), workers.files(tree)
    )
    if changes != row["edits"] or not set(changes) <= set(task["editable"]):
        raise ValueError("submission differs")
    if (not changes) != (row["status"] == "missing_edit"):
        raise ValueError("missing edit mismatch")
    return row


def ledger(plan, out):
    tasks = {t["id"]: t for t in plan["tasks"]}
    seen = set()
    rows = []
    root = out / "trials"
    keys = {s["key"] for s in plan["schedule"]}
    if root.exists() and any(p.name not in keys for p in root.iterdir()):
        raise ValueError("unexpected trial")
    for slot in plan["schedule"]:
        dest = root / slot["key"]
        if not (dest / "result.json").is_file():
            rows.append(
                dict(**slot, status="interrupted" if dest.exists() else "unrun", tokens=None)
            )
            continue
        try:
            if campaign.read(dest / "receipt.json") != evidence_hash(dest):
                raise ValueError("evidence changed")
            rows.append(_audit(plan, tasks[slot["task"]], slot, dest, seen))
        except (KeyError, OSError, ValueError, TypeError, AttributeError):
            rows.append(dict(**slot, status="invalid", reason="audit", tokens=None))
    return rows


def evidence_hash(dest):
    content = workers.files(dest)
    content.pop("receipt.json", None)
    return campaign.fingerprint(content)


def counts(rows):
    statuses = Counter(r["status"] for r in rows)
    passed = statuses["pass"]
    submitted = passed + statuses["fail"]
    observed = sum(r.get("observed_tokens", 0) for r in rows)
    unknown = sum(r["tokens"] is None and r["status"] != "unrun" for r in rows)
    return dict(
        statuses=dict(statuses),
        assigned=len(rows),
        submitted_accuracy=passed / submitted if submitted else None,
        submission_rate=submitted / len(rows),
        verified_per_assignment=passed / len(rows),
        observed_tokens=observed,
        unknown_costs=unknown,
        tokens_per_pass=observed / passed if passed and not unknown else None,
        seconds=sum(r.get("seconds", 0) for r in rows),
        handoff=dict(Counter(r.get("handoff") or "unknown" for r in rows)),
    )


def discordance(x):
    n, s = len(x), sum(x)
    return 2 * s * (n - s) / (n * (n - 1))


def unchanged(diffs, scale=1):
    """Exact equal-tail interval under within-pair sign exchangeability."""
    dist = {0: 1}
    for value in diffs:
        if value:
            nxt = Counter()
            for old, weight in dist.items():
                nxt[old + abs(value)] += weight
                nxt[old - abs(value)] += weight
            dist = nxt
    acc = 0
    for key in sorted(dist):
        acc += dist[key]
        if acc * 40 >= sum(dist.values()):
            return [key / (len(diffs) * scale), -key / (len(diffs) * scale)]


def _interval(tasks, delta, seed):
    rng = Random(seed)
    strata = [[delta[t["id"]] for t in tasks if t["area"] == a] for a in AREAS]
    n = len(tasks)
    samples = sorted(
        sum(sum(rng.choices(values, k=len(values))) for values in strata) / n for i in range(10000)
    )
    return [samples[249], samples[9749]]


def summarize(plan, rows, stops):
    by_key = {r["key"]: r for r in rows}
    if len(by_key) != len(rows) or set(by_key) != {slot["key"] for slot in plan["schedule"]}:
        raise ValueError("unbalanced ledger")
    tasks = plan["tasks"]
    complete = not stops and all(r["status"] in GRADES and r["tokens"] is not None for r in rows)
    arm_rows = {arm: [r for r in rows if r["arm"] == arm] for arm in ARMS}
    arm_rows["CodeBox"] = arm_rows["A"] + arm_rows["A2"]
    report = dict(
        scope="development only",
        complete=complete,
        stops=stops,
        groups={k: counts(v) for k, v in arm_rows.items()},
        blocks=[
            {arm: counts([r for r in rs if r["block"] == b]) for arm, rs in arm_rows.items()}
            for b in range(3)
        ],
    )
    if not complete:
        return report
    panel = {}
    margins = {}
    differences = []
    effects = {}
    for task in tasks:
        name = task["id"]
        draws = {a: [by_key[f"{name}.{b}.{a}"]["status"] for b in range(3)] for a in ARMS}
        values = {a: [int(x == "pass") for x in statuses] for a, statuses in draws.items()}
        x, y, d = values["A"], values["A2"], values["B"]
        differences.extend(i - j for i, j in zip(x, y))
        effects[name] = mean(x + y) - mean(d)
        panel[name] = dict(
            family=task["family"],
            area=task["area"],
            project=task["project"],
            outcomes=draws,
            codebox=mean(x + y),
            direct=mean(d),
            delta=effects[name],
            codebox_disagreement=discordance(x + y),
            direct_disagreement=discordance(d),
            codebox_all_three=comb(sum(x + y), 3) / comb(6, 3),
            direct_all_three=int(all(d)),
            failed_submissions=(draws["A"] + draws["A2"]).count("fail"),
        )
        margins[name] = dict(baseline={"solved": sum(x)}, candidate={"solved": sum(y)})
    report["families"] = panel
    report["variation"] = {
        key: mean(r[key] for r in panel.values())
        for key in (
            "codebox_disagreement",
            "direct_disagreement",
            "codebox_all_three",
            "direct_all_three",
        )
    }
    report["identical"] = dict(
        delta=mean(differences),
        A_wins=differences.count(1),
        A2_wins=differences.count(-1),
        conditional95=unchanged(differences),
        family_swap95=unchanged(
            [sum(differences[i : i + 3]) for i in range(0, len(differences), 3)], 3
        ),
    )

    def avg(predicate):
        group = [r["delta"] for r in panel.values() if predicate(r)]
        return mean(group) if group else None

    projects = sorted({t["project"] for t in tasks})
    report["workflow"] = dict(
        delta=mean(effects.values()),
        paired_family95=_interval(tasks, effects, plan["seed"]),
        by_area={a: avg(lambda r: r["area"] == a) for a in AREAS},
        without_project={p: avg(lambda r: r["project"] != p) for p in projects},
        copies_vs_direct={
            a: report["groups"][a]["verified_per_assignment"]
            - report["groups"]["B"]["verified_per_assignment"]
            for a in ("A", "A2")
        },
    )
    report["all_six"] = [n for n, r in panel.items() if r["codebox"] == 1]
    report["repeated_wrong_for_review"] = [
        n for n, r in panel.items() if r["failed_submissions"] >= 2
    ]
    report["delivery_only_losses"] = [
        n for n, r in panel.items() if not r["failed_submissions"] and r["codebox"] < 1
    ]
    report["optimistic_sign_only"] = calibration.headroom(
        dict(tasks=tasks, repeats=3, objective="quality", alpha=0.05), dict(tasks=margins)
    )
    return report
