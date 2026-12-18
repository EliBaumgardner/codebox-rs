"""Evidence and accounting checks shared by offline replay and live reports."""

import json
from pathlib import Path
from eval_suite import campaign as c, workers
from luna import cli_study, report

GRADES = report.GRADES


def lines(p):
    return [json.loads(line) for line in p.read_text().splitlines()] if p.is_file() else []


def credits(fresh, cached, out):
    if any(type(x) is not int or x < 0 for x in (fresh, cached, out)):
        raise ValueError("invalid token counts")
    return (10 * fresh + cached + 50 * out) / 4_000_000


def measure(dest, track, row, seen):
    us = lines(dest / "usage.jsonl")
    total = out = cached = comments = other = 0
    seconds = 0
    for i, u in enumerate(us):
        if u["status_code"] != 200 or not u["usage_observed"]:
            raise ValueError("unmetered")
        p, o = u["provider_prompt_tokens"], u["provider_completion_tokens"]
        credits(p, 0, o)
        if track == "luna":
            raw = c.read(dest / f"cli-{i}.json")
            values = cli_study.usage(raw)
            if (
                raw["exit"]
                or any(u[k] != v for k, v in values.items())
                or u["response_id"] in seen
            ):
                raise ValueError("CLI metering mismatch")
            seen.add(u["response_id"])
            seconds += u["seconds"]
            cached += u["cached_input"]
            for event in raw["events"]:
                if event["type"] == "item.completed":
                    comments += event["item"].get("phase") == "commentary"
                    other += event["item"]["type"] != "agent_message"
        else:
            if u["model"] != "coder" or u["counted_prompt_tokens"] != p:
                raise ValueError("provider drift")
            seconds += u["latency_ms"] / 1000
        total += p + o
        out += o
    if (
        not us
        or len(us) != row["calls"]
        or total != row["tokens"]
        or total != row["observed_tokens"]
    ):
        raise ValueError("incomplete usage")
    fresh = total - cached - out
    return dict(
        fresh=fresh,
        cached=cached if track == "luna" else None,
        output=out,
        model_seconds=round(seconds, 3),
        credits=credits(fresh, cached, out) if track == "luna" else None,
        commentary=comments,
        other_cli_actions=other,
    )


def validate(task, dest, track, row, seen):
    if row["status"] not in GRADES:
        raise ValueError("invalid observation")
    if row["passed"] != (row["status"] == "pass"):
        raise ValueError("grade mismatch")
    if (dest / "disagreement.json").exists():
        raise ValueError("unstable")
    if row["status"] != "missing_edit" and not all(
        (dest / f).is_file() for f in ("verifier.log", "regrade.log")
    ):
        raise ValueError("incomplete grade")
    edits = workers.changed(
        workers.files(Path(task["folder"]) / "workspace"),
        workers.files(dest / "submission"),
    )
    if (
        edits != row["edits"]
        or not set(edits) <= set(task["editable"])
        or bool(edits) == (row["status"] == "missing_edit")
    ):
        raise ValueError("edit mismatch")
    stats = measure(dest, track, row, seen)
    steps = [c.read(p) for p in dest.glob("step-*.json")]
    if len(steps) != row["calls"] or any(
        s["variant"] != row["arm"] or not s.get("matched", True) for s in steps
    ):
        raise ValueError("bad intervention")
    trace = lines(dest / "trace.jsonl")
    if not trace:
        raise ValueError("no trace")
    actions = [
        (i, a["name"]) for i, t in enumerate(trace) for a in t.get("tool_calls", [])
    ]
    reads = {"read", "read_file"}
    first = next(
        (i for i, n in actions if n in ("edit", "edit_file", "write", "write_file")),
        None,
    )
    last_hold = next(
        (i for i, t in enumerate(trace) if t.get("source") == "hold"), None
    )
    stats.update(
        changed_prompts=sum(s["before"] != s["after"] for s in steps),
        removed=sum(s.get("saved_bytes", s.get("saved_tokens", 0)) for s in steps),
        reads=sum(n in reads for _, n in actions),
        first_edit_step=first,
        after_hold=sum(t["source"] == "agent" for t in trace[last_hold + 1 :])
        if last_hold is not None
        else None,
    )
    return stats


def history(study):
    plan = c.read(study / "paired.json")
    if c.fingerprint(plan) != c.read(study / "summary.json")["digest"]:
        raise ValueError("plan mismatch")
    records = report.ledger(plan, study)
    seen = set()
    for arm, expected in (
        ("old", (99, 2432964, 4438845, 164115)),
        ("new", (118, 2499196, 7560162, 159115)),
    ):
        rows = [r for r in records if r["arm"] == arm and r["status"] != "unrun"]
        if len(rows) != 144 or any(r["status"] not in GRADES for r in rows):
            raise ValueError("incomplete archive")
        costs = [measure(study / "trials" / r["key"], "luna", r, seen) for r in rows]
        actual = (
            sum(r["passed"] for r in rows),
            *(sum(x[k] for x in costs) for k in ("fresh", "cached", "output")),
        )
        if actual != expected:
            raise ValueError("archive changed")
        print(arm, actual, credits(*actual[1:]))
    print("Verified CLI calls", len(seen))


if __name__ == "__main__":
    import sys

    history(Path(sys.argv[1]))
