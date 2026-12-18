"""Replay recorded read events against final snapshots. These are not wire token estimates."""

from collections import Counter, defaultdict
from pathlib import Path
import argparse
import json
from eval_suite import campaign as c, workers
from luna import report
from efficiency import audit, context


def replay(study):
    plan = c.read(study / "paired.json")
    rows = report.ledger(plan, study)
    totals = defaultdict(Counter)
    for r in rows:
        if r["status"] == "unrun":
            continue
        if r["status"] not in report.GRADES:
            raise ValueError("unverified trial")
        folder = study / "trials" / r["key"]
        tasks = folder / "submission"
        files = {k: (tasks / k).read_text() for k in workers.files(tasks)}
        trace = audit.lines(folder / "trace.jsonl")
        stats = totals[r["arm"] + "." + r["status"]]
        stats["trials"] += 1
        touched = False
        for entry in trace:
            results = {
                o["call_id"]: o["content"] for o in entry.get("observations", [])
            }
            for call in entry.get("tool_calls", []):
                if call["name"] not in context.READS:
                    continue
                body = results.get(call["id"])
                if not body:
                    continue
                name = context.full_path(call["arguments"])
                ident = call["id"]
                text = f"[TOOL_CALL id={ident} name=read] {json.dumps(call['arguments'])}\n[TOOL_RESULT id={ident} name=read status=OK]\n{body}\n[/TOOL_RESULT]"
                after = context.shared_cli(text, files)
                stats["reads"] += 1
                if text == after:
                    continue
                if (
                    not name
                    or files.get(name) != body
                    or context.digest(body) not in after
                ):
                    raise ValueError("dangling reference")
                if context.shared_cli(text, {}) != text:
                    raise ValueError("lost fallback")
                touched = True
                stats["eligible_reads"] += 1
                stats["segment_bytes_removed"] += len(text.encode()) - len(
                    after.encode()
                )
        stats["assignments_with_reference"] += touched
    return dict(
        segments=totals,
        scope="A single recorded read and the saved final file. Excludes missing and changed snapshots. No new grading or token prediction.",
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("study", type=Path)
    p.add_argument("output", type=Path)
    a = p.parse_args()
    c.write(a.output, replay(a.study))
