"""A local report built from audited data. No access to live inference."""

from html import escape
from pathlib import Path
import argparse
from eval_suite import campaign
from luna_report import CSS, FILTER, table, pct, tiles, points


def build(root, checks):
    p = campaign.read(root / "paired.json")
    summary = campaign.read(root / "summary.json")
    metrics = campaign.read(root / "diagnostics.json")
    ledger = campaign.read(root / "paired-ledger.json")
    if summary["digest"] != campaign.fingerprint(p) or summary["execution"]["reasons"]:
        raise ValueError("unverified comparison")
    stages = sorted(metrics, key=int)
    stage = stages[-1]
    stats = metrics[stage]
    data = ledger[: int(stage) * 2 * len(p["tasks"])]
    if campaign.read(root / f"look-{stage}.json")["records"] != campaign.fingerprint(data):
        raise ValueError("ledger changed")
    d = summary["stages"][stage]["decision"]
    titles = dict(old="Incumbent", new="Revised")
    text = {
        "gain": "Positive development signal",
        "harm": "Evidence of a decline",
        "futility": "No observed advantage at the first check",
        "inconclusive": "Improvement remains uncertain",
        "below_planning_gain": "Below the planning target",
    }
    if d["signal"] not in text:
        raise ValueError("nonterminal or invalid decision")
    out = [
        '<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">',
        "<title>CodeBox paired reliability</title><style>"
        + CSS
        + "@media(min-width:681px){.line{grid-template-columns:1fr 1.2fr 1.2fr}}</style><main>",
        '<div class="kicker">CodeBox development study &nbsp; / &nbsp; GPT-6 Luna Low</div>',
        "<h1>" + text[d["signal"]] + "</h1>",
        f"<p>Measured {len(p['tasks'])} C++ repairs with {stage} attempts per version. Both versions used the same CodeBox binary, CLI, deadline and checks. The revision makes the current worker state explicit and allows one clarification after an empty first action.</p>",
    ]
    for k in stages:
        r = metrics[k]
        decision = summary["stages"][k]["decision"]
        out.append(f"<h2>{k} attempts per task and version</h2>")
        rows = []
        for a, name in titles.items():
            s = r[a]
            rows.append(
                [
                    name,
                    s["assigned"],
                    s["statuses"].get("pass", 0),
                    s["statuses"].get("fail", 0),
                    s["statuses"].get("missing_edit", 0),
                    "<b>" + pct(s["verified_per_assignment"]) + "</b>",
                    pct(s["submitted_accuracy"])
                    if s["submitted_accuracy"] is not None
                    else "Unknown",
                    f"{s['tokens_per_pass']:,.0f}" if s["tokens_per_pass"] else "Unknown",
                ]
            )
        out.append(
            table(
                [
                    "Version",
                    "Attempts",
                    "Passed",
                    "Incorrect",
                    "Missing",
                    "Success",
                    "On edits",
                    "Tokens/pass",
                ],
                rows,
            )
        )
        lo, hi = decision["descriptive95"]
        out.append(
            f"<p>The revision changed the pass rate by <b>{points(decision['delta'])} points</b>. The one-sided randomization p-value for a gain was {decision['p_gain']:.4g} against a boundary of {decision['alpha']:.4g}. The descriptive family bootstrap interval was {points(lo)} to {points(hi)} points.</p>"
        )
        if decision["action"] == "continue":
            out.append(
                "<p>The gain was positive but unresolved. The controller added balanced repeats on every family.</p>"
            )
    out.append(
        '<p class="muted">The statistical decision uses prescheduled paired tests. The bootstrap interval describes the sample and does not adjust for stopping. A statistical signal cannot authorize production use.</p>'
    )
    inc,rev=stats["old"],stats["new"]
    extra=rev["observed_tokens"]-inc["observed_tokens"]
    cached=rev["cached"]-inc["cached"]
    out.append(f'<p>Reported usage changed by {extra:+,} tokens. Cached input changed by {cached:+,} tokens. Input excluding cache plus output changed by {extra-cached:+,} tokens. These are usage counts, not a bill.</p>')
    if d["holds"]:
        out.append(
            "<p><b>Reasons to withhold nomination</b> &nbsp; "
            + escape(", ".join(d["holds"]))
            + "</p>"
        )
    out.append("<h2>Reliability and cost</h2>")
    out.append(
        table(
            [
                "Version",
                "Same-task disagreement",
                "Pass all three",
                "Calls",
                "Tokens",
                "Mean seconds",
                "Repeated public passes",
            ],
            [
                [
                    title,
                    pct(stats[a]["disagreement"]),
                    pct(stats[a]["all_three"]),
                    stats[a]["calls"],
                    f"{stats[a]['observed_tokens']:,}",
                    round(stats[a]["average_seconds"], 1),
                    stats[a]["duplicate_examples"],
                ]
                for a, title in titles.items()
            ],
        )
    )
    fresh = stats["new"]
    out.append(
        f"<p>The revision requested clarification in {fresh['corrections']} assignments. Of those, {fresh['corrected_passes']} finished with a verified pass. A repeated public pass can be justified if a later edit needs checking. Token counts include cached input once and every completed call.</p>"
    )
    out.append(
        '<p class="muted">Disagreement is the fraction of pairs of draws on the same task that differ in success. Pass all three averages over three-draw subsets. Both measures weight families equally. A miss means the workspace contained no edit.</p>'
    )
    out.append("<h2>Planning estimates from the prior 45 families</h2>")
    rows = []
    for profile in ("standard", "precision"):
        for seed in (20261227, 20261228):
            f = campaign.read(checks / f"{profile}-{seed}.json")
            s = f["records"]
            rows.append(
                [
                    profile.title(),
                    seed,
                    ", ".join(str(x[0]) for x in f["looks"]),
                    *[pct(s[i]["gain"]["rate"]) for i in (1, 2, 3, 4)],
                ]
            )
    out.append(
        table(
            ["Profile", "Seed", "Looks", "False gain", "2 points", "5 points", "9.2 points"], rows
        )
    )
    out.append(
        "<p>Each cell estimates the fraction of 2,000 simulated comparisons that signaled a gain. These are conditional planning estimates before cost and safety checks. A longer schedule can exceed the live time budget.</p>"
    )
    out.append(
        "<h2>Explore the repairs</h2><p>Open a task for its request and each result. Attempts appear in block order.</p>"
    )
    out.append(
        '<div class="controls"><input type="search" aria-label="Search tasks" placeholder="Task or project"><select aria-label="Filter tasks"><option value="all">All tasks</option><option value="gain">More passes</option><option value="loss">Fewer passes</option><option value="change">Clarification used</option><option value="error">Incorrect edit</option><option value="missing">Missing edit</option></select><output></output></div>'
    )
    out.append(
        '<div class="line muted"><b>Task</b><span>Incumbent</span><span>Revised</span></div>'
    )
    for t in sorted(p["tasks"], key=lambda v: (v["area"], v["id"])):
        n = t["id"]
        subset = sorted(
            (r for r in data if r["task"] == n), key=lambda r: (r["block"], r["arm"] == "new")
        )
        old, new = [[r for r in subset if r["arm"] == a] for a in titles]
        cats = ["all"]
        if n in d["losses"]:
            cats.append("loss")
        if n in d["gains"]:
            cats.append("gain")
        if any(r["clarifications"] for r in new):
            cats.append("change")
        if any(r["status"] == "fail" for r in subset):
            cats.append("error")
        if any(r["status"] == "missing_edit" for r in subset):
            cats.append("missing")
        term = escape(" ".join([n, n.replace("_", " "), t["area"], t["project"]]).lower())
        out.append(
            f'<details data-name="{term}" data-categories="{" ".join(cats)}"><summary><span class="line"><b>{escape(n.replace("_", " "))}</b>{tiles(old)}{tiles(new)}</span></summary><div>'
        )
        out.append(
            f'<p class="kicker">{escape(t["area"])} / {escape(t["project"])}</p><p>{escape(t["prompt"])}</p>'
        )
        out.append(
            table(
                ["Block", "Version", "Result", "Handoff", "Extra calls", "Tokens", "Seconds"],
                [
                    [
                        r["block"] + 1,
                        titles[r["arm"]],
                        r["status"].replace("_", " "),
                        escape(str(r["handoff"])),
                        r["clarifications"],
                        f"{r['tokens']:,}",
                        round(r["seconds"], 1),
                    ]
                    for r in subset
                ],
            )
        )
        out.append("</div></details>")
    out.append(
        '<p class="muted">Development only. The tasks are reconstructed from three projects, with shared dependencies. They cannot establish reliability on unseen repositories. Neither workflow changes the underlying model weights.</p>'
    )
    return "".join(out) + "</main><script>" + FILTER + "</script></html>"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for k in ("root", "checks", "out"):
        parser.add_argument(k, type=Path)
    args = parser.parse_args()
    args.out.write_text(build(args.root, args.checks))
