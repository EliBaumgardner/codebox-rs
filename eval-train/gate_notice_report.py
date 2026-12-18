"""Summarize the isolated paired pilot. Keep failed, interrupted and unstarted attempts."""

import json
from pathlib import Path
from statistics import median
import subprocess
import sys

from gate_notice import TASKS, findings, variant
from promotion.common import fingerprint, read, write
from luna.report import evidence_hash

ARMS = ("current", "notice")


def summary(rows):
    passes = sum(r["grade"] == "pass" for r in rows)
    total = sum(r["tokens"] for r in rows)
    times = [r["seconds"] for r in rows]
    return dict(
        n=len(rows),
        passes=passes,
        failed=sum(r["grade"] == "fail" for r in rows),
        missing=sum(not r["edits"] for r in rows),
        tokens=total,
        per_pass=total / passes if passes else None,
        cached=sum(r["cached"] for r in rows),
        calls=sum(r["calls"] for r in rows),
        affected=sum(bool(r["findings"]) for r in rows),
        held=sum(r["handoff"] == "held" for r in rows),
        answered=sum(r["handoff"] == "answered" for r in rows),
        answered_pass=sum(
            r["handoff"] == "answered" and r["grade"] == "pass" for r in rows
        ),
        median=median(times) if times else None,
        worst=max(times, default=None),
    )


def review_pairs(records):
    """Flag changes requiring human inspection without inferring what an answer claimed."""

    def answered_wrong(row):
        return row["grade"] != "pass" and row["handoff"] == "answered"

    flags = {}
    for name, pair in records.items():
        if set(pair) != set(ARMS):
            flags[name] = ["incomplete"]
            continue
        old, new = (pair[arm] for arm in ARMS)
        reasons = []
        if old["grade"] == "pass" and new["grade"] != "pass":
            reasons.append("lost_pass")
        if old["handoff"] == "answered" and new["handoff"] != "answered":
            reasons.append("lost_answer")
        if old["edits"] and not new["edits"]:
            reasons.append("lost_edit")
        if not answered_wrong(old) and answered_wrong(new):
            reasons.append("new_answer_without_pass")
        if reasons:
            flags[name] = reasons
    return flags


def measure(root):
    subprocess.run(
        ["sha256sum", "-c", "notice.lock"],
        cwd=root,
        check=True,
        stdout=subprocess.DEVNULL,
    )
    a, b = [root / arm / "paired/delivery.py" for arm in ARMS]
    if variant(a.read_text()) != b.read_text():
        raise ValueError("intervention drift")
    identities_by_arm = {}
    for arm in ARMS:
        cmd = "from luna.cli_host import host_digest; from rrsi.transport import version; print(host_digest(),version())"
        identities_by_arm[arm] = subprocess.check_output(
            [sys.executable, "-c", cmd], cwd=root / arm, text=True
        ).split()
    records = {}
    exceptions = {}
    identifiers = set()
    identities = set()
    for name in ("frame_clock",) + TASKS:
        records[name] = {}
        for arm in ARMS:
            out = root / "pairs" / (name + "-" + arm)
            if not (out / "summary.json").exists():
                observed = []
                for path in sorted(out.glob("trials/*/usage.jsonl")):
                    observed.extend(map(json.loads, path.read_text().splitlines()))
                exceptions[out.name] = dict(
                    status="unstarted" if not out.exists() else "incomplete",
                    observed_tokens=sum(
                        x["provider_prompt_tokens"] + x["provider_completion_tokens"]
                        for x in observed
                    ),
                )
                continue
            plan = read(out / "plan.json")
            result = read(out / "summary.json")
            (task,) = plan["tasks"]
            (slot,) = plan["schedule"]
            dest = out / "trials" / slot["key"]
            receipt = read(dest / "result.json")
            usage = list(
                map(json.loads, (dest / "usage.jsonl").read_text().splitlines())
            )
            trace = list(
                map(json.loads, (dest / "trace.jsonl").read_text().splitlines())
            )
            cli = plan["cli"]
            identities.add(
                (
                    plan["image"],
                    plan["release"]["binary"],
                    cli["cli_sha256"],
                    plan["model"],
                    plan["reasoning_effort"],
                )
            )
            if (
                name != task["id"]
                or plan["delivery"] != "state-aware"
                or cli.get("repair_profile", "control") != "control"
                or result["plan"] != fingerprint(plan)
                or plan["release"] != result["release"]
                or receipt["tokens"] != result["tokens"]
                or receipt["status"] != result["grade"]
                or result["evidence"] != read(dest / "receipt.json")
                or result["evidence"] != evidence_hash(dest)
                or receipt["handoff"] != result["handoff"]
                or receipt["edits"] != result["edits"]
                or not 0 < result["tokens"] <= 200000
                or not 0 < result["calls"] <= 6
                or [cli["host_sha256"], plan["controller"]] != identities_by_arm[arm]
                or len(usage) != result["calls"]
                or sum(
                    r["provider_prompt_tokens"] + r["provider_completion_tokens"]
                    for r in usage
                )
                != result["tokens"]
            ):
                raise ValueError("pilot evidence drift")
            for r in usage:
                if not r["response_id"] or r["response_id"] in identifiers:
                    raise ValueError("reused call")
                identifiers.add(r["response_id"])
            records[name][arm] = dict(
                result,
                task=task["sha256"],
                host=cli["host_sha256"],
                first_request=usage[0]["request_digest"],
                controller=plan["controller"],
                seconds=receipt["seconds"],
                cached=sum(r["cached_input"] for r in usage),
                findings=findings(trace),
                correction_count=sum(
                    read(dest / f"request-{i}.json")["repair_state"]["correction"]
                    for i in range(len(usage))
                ),
                output_tokens=sum(r["provider_completion_tokens"] for r in usage),
                trace_steps=len(trace) - 1,
                stop_findings=bool(read(dest / "output.jsonl").get("stop_findings")),
                public_example="example completed"
                in (dest / "verifier.log").read_text(errors="replace"),
            )
    if len(identities) != 1:
        raise ValueError("changed configuration")
    paired = [name for name in TASKS if len(records[name]) == 2]
    for name, pair in records.items():
        if len(pair) == 2:
            control, test = map(pair.get, ARMS)
            if (
                control["task"] != test["task"]
                or control["first_request"] != test["first_request"]
                or control["host"] == test["host"]
            ):
                raise ValueError("unmatched first request")
    return dict(
        identity=list(identities.pop()),
        records=records,
        review=review_pairs({name: records[name] for name in TASKS}),
        probe_review=review_pairs({"frame_clock": records["frame_clock"]}),
        exceptions=exceptions,
        observed=sum(r["tokens"] for x in records.values() for r in x.values())
        + sum(x["observed_tokens"] for x in exceptions.values()),
        paired=paired,
        by_arm={
            a: summary([records[t][a] for t in TASKS if a in records[t]]) for a in ARMS
        },
        common={a: summary([records[t][a] for t in paired]) for a in ARMS},
    )


if __name__ == "__main__":
    result = measure(Path(sys.argv[1]).resolve())
    write(Path(sys.argv[2]), result)
    print(result["by_arm"], result["exceptions"], fingerprint(result))
