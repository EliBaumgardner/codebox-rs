"""Verify immutable trial evidence and publish each track when terminal."""

import argparse
import math
import os
import tempfile
import time
from collections import Counter
from statistics import median
from pathlib import Path
from eval_suite import campaign as c
from efficiency import audit, prepare, run
from efficiency_precision import pilot


def publish(path, text):
    with tempfile.NamedTemporaryFile(dir=path.parent, mode="w", delete=False) as f:
        f.write(text + "\n")
        f.flush()
        os.fsync(f.fileno())
    os.replace(f.name, path)


def per(value, n):
    return value / n if n else None


def num(value, digits=3):
    return "n/a" if value is None else f"{value:,.{digits}f}"


def change(a, b):
    return "n/a" if not a or b is None else f"{100 * (b / a - 1):+.1f}%"


def extras(folder):
    trace = audit.lines(folder / "trace.jsonl")
    output = c.read(folder / "output.jsonl")
    extras = [r.get("extra") or {} for r in trace]
    first = next(
        (i for i, e in enumerate(extras) if (e.get("stop_gate") or {}).get("held")),
        None,
    )
    tools = [act["name"] for r in trace for act in r.get("tool_calls", [])]
    return dict(
        restarts=sum(bool(e.get("context_restart")) for e in extras),
        length=sum("length" in str(e.get("unanswered", "")).lower() for e in extras),
        after_hold=sum(t["source"] == "agent" for t in trace[first + 1 :])
        if first is not None
        else 0,
        tools_before_edit=next(
            (
                i
                for i, n in enumerate(tools)
                if n in ("edit", "write", "edit_file", "write_file")
            ),
            len(tools),
        ),
        interventions=output.get("guardrail_interventions"),
        policy=c.fingerprint(output["policy"]),
        visible="example completed"
        in (folder / "verifier.log").read_text(errors="replace"),
    )


def phase_audit(folder, rows):
    """Distinguish work before the shared treatment can act from later calls."""
    from efficiency.audit import credits
    from collections import defaultdict

    costs = defaultdict(float)
    entries = defaultdict(int)
    digests = defaultdict(dict)
    no_change = []
    for row in rows:
        if row["status"] not in audit.GRADES:
            continue
        trial = folder / row["key"]
        arm = row["arm"]
        for i, u in enumerate(audit.lines(trial / "usage.jsonl")):
            key = arm + ("_first" if i == 0 else "_later")
            costs[key] += credits(
                u["provider_prompt_tokens"] - u["cached_input"],
                u["cached_input"],
                u["provider_completion_tokens"],
            )
            entries[key] += 1
        if arm in ("control", "shared"):
            digests[row["task"]][arm] = c.read(trial / "cli-0.json")["protocol_sha256"]
        if arm == "shared" and not row["changed_prompts"]:
            no_change.append(row["task"])
    pairs = [d for d in digests.values() if len(d) == 2]
    return dict(
        first_matches=sum(d["control"] == d["shared"] for d in pairs),
        pairs=len(pairs),
        no_change=no_change,
        costs=dict(costs),
        calls=dict(entries),
    )


def aggregate(rows, track):
    n = len(rows)
    counts = Counter(r["status"] for r in rows)
    good = [r for r in rows if r["status"] in audit.GRADES]
    passes = counts["pass"]
    seconds = sorted(r["seconds"] for r in good)
    answered = sum(r["passed"] and r["handoff"] == "answered" for r in good)
    totals = {
        k: sum(r[k] for r in good)
        for k in [
            "fresh",
            "output",
            "tokens",
            "calls",
            "changed_prompts",
            "removed",
            "model_seconds",
            "reads",
            "after_hold",
            "restarts",
            "length",
            "tools_before_edit",
            "commentary",
            "other_cli_actions",
        ]
    }
    totals.update(
        seconds=sum(seconds),
        cached=sum(r["cached"] for r in good) if track == "luna" else None,
    )
    cost = sum(r["credits"] for r in good) if track == "luna" else totals["tokens"]
    cost = cost if len(good) == n and n else None
    return dict(
        totals,
        n=n,
        passed=passes,
        answers=answered,
        wrong=counts["fail"],
        missing=counts["missing_edit"],
        invalid=n - len(good),
        statuses=dict(counts),
        cost=cost,
        per_pass=per(cost, passes) if cost is not None else None,
        per_task=per(cost, n) if cost is not None else None,
        raw_per_pass=per(totals["tokens"], passes) if cost is not None else None,
        time_per_pass=per(sum(seconds), passes) if cost is not None else None,
        model_per_pass=per(totals["model_seconds"], passes)
        if cost is not None
        else None,
        median=median(seconds) if seconds else None,
        tail=seconds[math.ceil(0.95 * len(seconds)) - 1] if seconds else None,
    )


def eligible(base, a, full):
    if not full or a["invalid"] or base["invalid"]:
        return "Incomplete evidence"
    if not a["changed_prompts"]:
        return "No measured intervention"
    if a["per_pass"] is None or base["per_pass"] is None:
        return "No cost ratio"
    if a["per_pass"] >= base["per_pass"]:
        return "No savings per pass"
    if (
        a["passed"] < base["passed"]
        or a["answers"] < base["answers"]
        or a["missing"] > base["missing"]
    ):
        return "Quality or delivery hold"
    if a["median"] > base["median"] or a["tail"] > base["tail"]:
        return "Timing review"
    return "Diagnostic lead only"


def report(root, track):
    folder = root / track
    status = c.read(folder / "status.json")
    manifest = c.read(folder / "manifest.json")
    if status["manifest"] != c.fingerprint(manifest):
        raise ValueError("manifest changed")
    full = c.read(root / "full.json")
    ready = c.read(root / "ready.json")
    if c.fingerprint(full) != ready["full"] or ready != manifest["qualification"]:
        raise ValueError("qualification changed")
    jobs = manifest["schedule"]
    rows = status["rows"]
    if len(rows) > len(jobs) or (
        status["state"] == "complete" and len(rows) != len(jobs)
    ):
        raise ValueError("invalid execution ledger")
    if sum(r.get("observed_tokens", 0) for r in rows) != status["observed"]:
        raise ValueError("exposure mismatch")
    if jobs[len(rows) :] != status["unrun"]:
        raise ValueError("bad unrun ledger")
    seen = set()
    tasks = {t["id"]: t for t in [*full["tasks"], ready["probe"]]}
    for slot, r in zip(jobs, rows):
        dest = folder / slot["key"]
        if run.replay(dest, track, slot, tasks[slot["task"]], seen) != r:
            raise ValueError("evidence differs")
        if r["status"] in audit.GRADES:
            r.update(extras(dest))
    probes = [r for r in rows if r["task"] == "probe"]
    scored = [r for r in rows if r["task"] != "probe"]
    arms = prepare.ARMS[track]
    stats = {a: aggregate([r for r in scored if r["arm"] == a], track) for a in arms}
    cost = "estimated Standard credits" if track == "luna" else "provider tokens"
    title = "Luna Low" if track == "luna" else "Local coder xhigh"
    text = [
        f"# {title} development pilot",
        "",
        f"**{status['state'].title()}**. {len(scored)} of {len(arms) * 6} scored assignments recorded. {len(probes)} delivery probes. {len(status['unrun'])} unrun. {status['reason'] or ''}",
        "",
        f"Study \x60{root.resolve().parent.name}\x60. Manifest \x60{status['manifest']}\x60.",
        "",
        f"Observed tokens on recorded attempts including probes {status['observed']:,}. Cost unit is {cost}. Probes are excluded below. A missing measurement withholds the cost ratio. Duration includes grading.",
        "",
        "One draw per family and arm. No release decision or statistical equivalence claim. Timing is descriptive. Worker contention and cache reuse can affect it.",
    ]
    if track == "luna":
        text += [
            "",
            "Using [Standard rates](https://help.openai.com/en/articles/12642688-chatgpt-rate-card-for-plus-pro-and-business) per million tokens of 2.5 fresh, 0.25 cached and 12.5 output. Speed is assumed from the default CLI configuration. These estimates do not measure a subscription debit.",
        ]
    text += [
        "",
        "## Scored assignments",
        "",
        "| Arm | Pass | Wrong | Missing | Invalid or timeout | Pass with answer | Total tokens | Cost | Cost per pass | Median s | p95 s |",
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|",
    ]
    for a, s in stats.items():
        text.append(
            f"| {a} | {s['passed']} | {s['wrong']} | {s['missing']} | {s['invalid']} | {s['answers']} | {s['tokens']:,} | {num(s['cost'], 5)} | {num(s['per_pass'], 5)} | {num(s['median'], 1)} | {num(s['tail'], 1)} |"
        )
    all_cost = aggregate(rows, track)
    text += [
        "",
        f"All attempts including delivery checks used {num(all_cost['cost'], 5)} {cost}.",
        "",
        "Control uses the standard worker protocol for this study. Shared replaces duplicate full reads with references. Order gives Luna a single typed work order.",
        "",
        "## Where the cost changed",
        "",
    ]
    index = {(r["arm"], r["task"]): r for r in scored}
    decisions = {}
    for arm, s in stats.items():
        detail = (
            f"{s['fresh']:,} fresh input, {s['cached']:,} cached input, {s['commentary']} progress events, other CLI actions {s['other_cli_actions']}"
            if track == "luna"
            else f"{s['fresh']:,} input, {s['restarts']} context restarts, {s['length']} recorded length stops"
        )
        text += [
            f"- **{arm}**. {detail}, {s['output']:,} output, {s['calls']} calls. Reads {s['reads']}. {s['changed_prompts']} changed prompts. {s['removed']:,} {'request bytes' if track == 'luna' else 'input tokens'} removed before inference. {num(s['model_per_pass'], 1)} model seconds per pass. {num(s['time_per_pass'], 1)} elapsed seconds per pass."
        ]
        if arm == "control":
            continue
        losses = []
        wins = []
        concerns = []
        for t in ready["selected"]:
            b = index.get(("control", t), {})
            r = index.get((arm, t), {})
            if any(v.get("status") not in audit.GRADES for v in (b, r)):
                continue
            if b["policy"] != r["policy"]:
                raise ValueError("policy changed")
            if b["passed"] and not r["passed"]:
                losses.append(t)
            if not b["passed"] and r["passed"]:
                wins.append(t)
            if (b["handoff"] == "answered" and r["handoff"] != "answered") or (
                b["edits"] and not r["edits"]
            ):
                concerns.append(t)
        b = stats["control"]
        verdict = eligible(b, s, status["state"] == "complete")
        if losses or concerns:
            verdict = "Review individual regressions"
        decisions[arm] = dict(
            verdict=verdict, losses=losses, wins=wins, delivery=concerns
        )
        text += [
            "  - "
            + verdict
            + f". Cost per pass {change(b['per_pass'], s['per_pass'])}. Wins {', '.join(wins) or 'none'}. Losses {', '.join(losses) or 'none'}. Delivery concerns {', '.join(concerns) or 'none'}."
        ]
    text += [
        "",
        "## Individual attempts",
        "",
        "| Family | Arm | Grade | Handoff | Calls | Tokens | Seconds | Changed prompts |",
        "|---|---|---|---|---:|---:|---:|---:|",
    ]
    for r in rows:
        text.append(
            f"| {r['task']} | {r['arm']} | {r['status']} | {r.get('handoff') or 'n/a'} | {r.get('calls', 'n/a')} | {r.get('tokens') or 'unknown'} | {num(r.get('seconds'), 1)} | {r.get('changed_prompts', 'n/a')} |"
        )
    text += [
        "",
        "Full exposure, individual timings and counts are in the adjacent machine-readable summary. Costs are across all graded and missing attempts. Any unresolved invalid row makes comparison inconclusive.",
    ]
    summary = dict(
        state=status["state"],
        manifest=status["manifest"],
        arms=stats,
        decisions=decisions,
        rows=rows,
        unrun=status["unrun"],
    )
    if track == "luna" and status["state"] == "complete":
        phases = phase_audit(folder, scored)
        summary["phases"] = phases
        text += [
            "",
            "## When the change took effect",
            "",
            f"Control and shared started with identical rendered prompts on {phases['first_matches']} of {phases['pairs']} families. An edit proposed on that first call cannot be attributed to a later read reference. No shared prompt changed on {', '.join(phases['no_change']) or 'none of the families'}.",
            "",
            "| Arm | First call credits | Later credits | Later calls |",
            "|---|---:|---:|---:|",
        ]
        for arm in arms:
            text.append(
                f"| {arm} | {num(phases['costs'][arm + '_first'], 5)} | {num(phases['costs'].get(arm + '_later', 0), 5)} | {phases['calls'].get(arm + '_later', 0)} |"
            )
        text += [
            "",
            "Later requests depend on earlier generated code and cache reuse. This breakdown is descriptive and cannot isolate causation.",
        ]
    precision = pilot(summary, track)
    c.write(folder / "uncertainty.json", precision)
    if "results" in precision:
        text += [
            "",
            "## Sampling uncertainty",
            "",
            "The ranges below resample six whole families 5,000 times. They are descriptive. A missing endpoint means too many draws had zero passes. The cost ratio compares cost per pass with control. A ratio below one favors the change.",
            "",
        ]
        for arm, row in precision["results"].items():
            bounds = row["descriptive"]
            ratio = bounds["cost_ratio"]
            gain = bounds["accuracy_delta"]
            text.append(
                f"- **{arm}**. Cost ratio {num(row['observed'][0])}, 95% range {num(ratio['lo'])} to {num(ratio['hi'])}. Accuracy change {100 * row['observed'][1]:+.1f} points, range {100 * gain['lo']:+.1f} to {100 * gain['hi']:+.1f}."
            )
    c.write(folder / "summary.json", summary)
    publish(folder / "report.md", "\n".join(text))
    return summary


def compare(root, reports):
    text = [
        "# Shared full-read optimization",
        "",
        "Cross-model diagnostic on common families. Changes are relative to each model's own control. The Luna work-order change has no local equivalent.",
        "",
    ]
    groups = {}
    for track, summary in reports.items():
        groups[track] = {
            (r["task"], r["arm"]): r
            for r in summary["rows"]
            if r["task"] != "probe" and r["status"] in audit.GRADES
        }
    common = sorted(
        t
        for t, a in groups["luna"]
        if a == "control"
        and all((t, arm) in g for g in groups.values() for arm in ("control", "shared"))
    )
    text += [f"Common complete pairs {len(common)} of 6.", ""]
    for track in ("luna", "local"):
        g = groups[track]
        base, new = (
            aggregate([g[t, a] for t in common], track) for a in ("control", "shared")
        )
        text += [
            f"## {track.title()}",
            "",
            f"{reports[track]['state'].title()}. Verified passes {base['passed']} to {new['passed']}. Answered passes {base['answers']} to {new['answers']}. Missing edits {base['missing']} to {new['missing']}. Total cost {change(base['cost'], new['cost'])}. Cost per pass {change(base['per_pass'], new['per_pass'])}. Elapsed seconds per pass {change(base['time_per_pass'], new['time_per_pass'])}. Median time {change(base['median'], new['median'])}. Changed prompts {new['changed_prompts']}.",
            "",
        ]
    text += [
        "| Family | Luna control | Luna shared | Local control | Local shared |",
        "|---|---|---|---|---|",
    ]
    for t in common:
        text.append(
            "| "
            + t
            + " | "
            + " | ".join(
                g[t, a]["status"] + " / " + (g[t, a]["handoff"] or "unknown")
                for g in (groups["luna"], groups["local"])
                for a in ("control", "shared")
            )
            + " |"
        )
    text += [
        "",
        "Keep the incumbent. A change with no altered requests provides no evidence for transfer. A small pilot cannot establish retained accuracy. Any follow-up needs a new manifest and disjoint confirmation families.",
    ]
    publish(root / "comparison.md", "\n".join(text))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("--watch", action="store_true")
    a = p.parse_args()
    done = {}
    while True:
        for track in ("luna", "local"):
            status = a.root / track / "status.json"
            if track in done or not status.exists():
                continue
            terminal = c.read(status)["state"] != "running"
            if terminal or not a.watch:
                data = report(a.root, track)
                if terminal:
                    done[track] = data
        if len(done) == 2:
            compare(a.root, done)
            return
        if not a.watch:
            return
        time.sleep(10)


if __name__ == "__main__":
    main()
