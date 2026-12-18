"""Development evidence. Only aggregate, enumerated fields cross the proposer boundary."""

from collections import Counter, defaultdict
import gzip
import json
import re
from pathlib import Path

from promotion.common import digest, fingerprint, read, write
from eval_suite.capsules import load_all_capsules


def trace(path):
    stats = Counter()
    if not path.is_file():
        return {}
    with (gzip.open if path.suffix == ".gz" else open)(path, "rt") as stream:
        for line in stream:
            event = json.loads(line)
            observations = {o["call_id"]: o for o in event.get("observations", [])}
            stats["holds"] += int(bool((event.get("extra") or {}).get("stop_gate")))
            for tool in event.get("tool_calls", []):
                reply = observations.get(tool.get("id"), {})
                name = tool.get("name")
                if name in {"write", "edit", "edit_file", "write_file"}:
                    stats["writes"] += 1
                    stats["errors"] += int(bool(reply.get("is_error")))
                if name in {"run_shell", "shell"} and re.search(
                    r"\bsh\s+check\.sh\b", str(tool.get("arguments", {}))
                ):
                    stats["public_passes"] += int(
                        "[exit code 0]" in reply.get("content", "")
                    )
                    stats["public_checks"] += 1
    return dict(stats)


def classify(status, stats):
    if status == "missing_edit":
        return (
            "write_without_saved_change"
            if stats.get("writes")
            else "no_write_observed"
            if stats
            else "missing_edit"
        )
    if status == "fail":
        return (
            "public_pass_incomplete_repair"
            if stats.get("final_example_pass")
            else "wrong_edit"
        )
    return "success" if status == "pass" else "ungraded"


def archived(folder):
    plan = read(folder / "plan.json")
    tasks = {t["id"]: t for t in plan["tasks"]}
    path = folder / "paired-ledger.json"
    if not path.exists():
        path = folder / "ledger.json"
    records = []
    for row in read(path):
        task = tasks[row["task"]]
        if (
            task["split"] != "evolve"
            or not re.fullmatch(r"[\w.-]+", row["key"])
            or row["key"] in (".", "..")
        ):
            raise ValueError("development only")
        trial = folder / "trials" / row["key"]
        orig = trial / "trace.jsonl"
        facts = trace(orig)
        status = row["status"]
        log = trial / "verifier.log"
        if status == "fail" and log.is_file():
            facts["final_example_pass"] = log.read_text(errors="replace").startswith(
                "example completed"
            )
        if status in ("pass", "fail", "missing_edit") and row["passed"] != (
            status == "pass"
        ):
            raise ValueError("contradictory outcome")
        records.append(
            dict(
                key=row["key"],
                arm=row["arm"],
                family=task["family"],
                case=task["case"],
                binary=plan["binary"]["sha256"] if row["arm"] != "B" else None,
                source=plan.get("revision"),
                status=status,
                mechanism=classify(status, facts),
                facts=facts,
                handoff=row.get("handoff"),
                tokens=row["tokens"],
                seconds=row.get("seconds"),
                trace=digest(orig) if orig.is_file() else None,
            )
        )
    if len({x["key"] for x in records}) != len(records):
        raise ValueError("duplicate assignment")
    return dict(ledger=digest(path), plan=digest(folder / "plan.json"), records=records)


def sessions(manifest):
    # This explicit allowlist is local to the operator. Never crawl arbitrary user sessions.
    items = read(manifest)
    result = []
    for item in items:
        if item["split"] != "evolve":
            raise ValueError("private session")
        path = Path(item["path"])
        if digest(path) != item["sha256"]:
            raise ValueError("session changed")
        facts = trace(path)
        cause = (
            "repeated_public_checks"
            if facts.get("public_checks", 0) > 1
            else "stop_gate_finding"
            if facts.get("holds")
            else "ungraded"
        )
        result.append(
            dict(
                key=digest(path),
                family=item["family"],
                case=item["case"],
                arm="session",
                status="ungraded",
                mechanism=cause,
                facts=facts,
                source=item["revision"],
                trace=digest(path),
            )
        )
    return result


def capsules(folder):
    for c in load_all_capsules(folder):
        if c.split != "evolve":
            continue
        # A capsule without a verified session is a lead, never an outcome.
        yield dict(
            key=c.id,
            arm="session",
            family=fingerprint([c.subject, c.cause]),
            case=c.id,
            source=c.commit,
            status="ungraded",
            mechanism="reported_issue",
            facts={},
        )


def summarize(records):
    groups = defaultdict(set)
    passed = defaultdict(list)
    tally = defaultdict(Counter)
    for row in records:
        tally[row["arm"]][row["status"]] += 1
        if row["mechanism"] not in {
            "ungraded",
            "reported_issue",
            "wrong_edit",
            "public_pass_incomplete_repair",
            "missing_edit",
            "success",
            "write_without_saved_change",
            "no_write_observed",
            "stop_gate_finding",
            "repeated_public_checks",
        }:
            raise ValueError("unrecognized failure classifier")
        if row["arm"] == "B" or row["status"] == "unrun":
            continue
        if row["status"] == "pass":
            passed[row["family"]].append(row["key"])
        elif row["mechanism"] != "ungraded":
            groups[row["mechanism"]].add(row["family"])
    examples = {}
    safe = []
    for name, families in sorted(groups.items()):
        rows = [x for x in records if x["mechanism"] == name and x["arm"] != "B"]
        refs = [r["key"] for r in rows]
        controls = [key for f in sorted(families) for key in passed[f]]
        key = fingerprint([name, refs, controls])
        examples[key] = dict(affected=refs, controls=controls)
        if len(families) >= 2 and name not in ("reported_issue", "ungraded"):
            safe.append(
                dict(
                    id=key,
                    mechanism=name,
                    families=len(families),
                    observations=len(refs),
                    families_with_success=len(families & passed.keys()),
                    holds=sum(bool(x["facts"].get("holds")) for x in rows),
                )
            )
    return dict(counts=dict(tally), examples=examples, summary=safe)


def inventory(source, out, session_manifest=None, capsule_dir=None):
    data = archived(source)
    rows = data["records"]
    if session_manifest:
        rows.extend(sessions(session_manifest))
    if capsule_dir:
        rows.extend(capsules(capsule_dir))
    report = summarize(rows)
    write(out / "evidence.json", dict(**data, **report))
    return dict(
        counts=report["counts"],
        summary=report["summary"],
        digest=digest(out / "evidence.json"),
    )


def feedback(directory, tasks, rows):
    """Restrict new failure feedback to the development families in this lane."""
    from eval_suite.campaign import _key

    families = {t["id"]: t["family"] for t in tasks if t["split"] == "evolve"}
    records = []
    for r in rows:
        if r["task"] not in families or r["arm"] not in {"child", "parent"}:
            continue
        key = _key(r["arm"], r["task"], r["repeat"])
        trial = directory / "trials" / key / "0"
        facts = trace(trial / "trace.jsonl")
        if (trial / "verifier.log").exists():
            facts["final_example_pass"] = (
                (trial / "verifier.log")
                .read_text(errors="replace")
                .startswith("example completed")
            )
        records.append(
            dict(
                key=key,
                family=families[r["task"]],
                arm=r["arm"],
                status=r["status"],
                mechanism=classify(r["status"], facts),
                facts=facts,
            )
        )
    return summarize(records)
