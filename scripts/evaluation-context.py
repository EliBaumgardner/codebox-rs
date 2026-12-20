"""Validate the entire log. Print current topics unless history was requested."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1] / "eval-train"
LINKS = ("extends", "refines", "related", "supersedes")
# The PC checkout holds the live decision log; other checkouts read it there.
ACTIVE_HOST = "codebox@llm-server"
ACTIVE_ROOT = "/home/codebox/src/codebox-rs"


def relay():
    command = shlex.join(["python3", "-B", "scripts/evaluation-context.py", *sys.argv[1:]])
    return subprocess.run(
        ["ssh", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8", ACTIVE_HOST,
         f"cd {ACTIVE_ROOT} && {command}"]
    ).returncode


def values(record, name):
    value = record.get(name, [])
    if isinstance(value, str):
        return [value]
    if not isinstance(value, list) or not all(isinstance(v, str) and v for v in value):
        raise ValueError(f"{record['id']}: invalid {name}")
    return value


def index_records(records):
    if not isinstance(records, list) or not records:
        raise ValueError("empty decision log")
    index = {}
    for n, row in enumerate(records):
        key = row["id"]
        if not isinstance(key, str) or not key or key in index:
            raise ValueError(f"invalid or duplicate decision ID: {key}")
        for relation in LINKS:
            for source in values(row, relation):
                if source not in index:
                    raise ValueError(
                        f"{key}: missing or forward {relation} reference: {source}"
                    )
        index[key] = n
        for topic, source in row.get("updates", {}).items():
            if not topic.strip() or source not in index:
                raise ValueError(f"{key}: invalid update for {topic}: {source}")
    return index


def context(records, start=None):
    index = index_records(records)
    if start is None:
        return records[::-1]
    if start not in index:
        raise ValueError(f"unknown decision: {start}")
    pending = [start]
    selected = set()
    while pending:
        key = pending.pop()
        if key in selected:
            continue
        selected.add(key)
        pending.extend(values(records[index[key]], "extends"))
    return [row for row in records if row["id"] in selected]


def describe_measurement(root, spec, versions):
    path = (root / spec["file"]).resolve()
    if not path.is_relative_to((root / "results").resolve()):
        raise ValueError("measurement must be a local result")
    try:
        raw = path.read_bytes()
    except OSError:
        return {"warning": "measurement missing or unreadable"}
    if hashlib.sha256(raw).hexdigest() != spec["sha256"]:
        return {"warning": "measurement digest changed"}
    result = json.loads(raw)["result"]
    design = result["design"]
    mismatches = [
        k
        for k in ("controller", "qualification")
        if not versions.get(k) or design[k] != versions[k]
    ]
    info = dict(file=spec["file"], source={k: design[k] for k in versions}, rates=[])
    if mismatches:
        info["warning"] = "historical only, changed or unavailable " + ", ".join(
            mismatches
        )
        return info
    for label, case, policy, endpoint in spec["show"]:
        metric = result["pooled"][case][policy][endpoint]
        n = result["starts_per_case"]
        count = metric["count"]
        if (
            type(n) is not int
            or n <= 0
            or type(count) is not int
            or not 0 <= count <= n
        ):
            raise ValueError("invalid measurement denominator or count")
        if count != sum(r[policy][endpoint] for r in result["replications"][case]):
            raise ValueError("replication counts disagree")
        lo, hi = metric["mc95"]
        info["rates"].append(
            f"{label} ({policy}) {count:,}/{n:,} = {count / n:.3%} [MC 95% {lo:.3%} to {hi:.3%}]"
        )
    return info


def overview(records, root, versions, start=None):
    selected = context(records, start)
    by_id = {row["id"]: row for row in records}
    topics = {}
    revisions = {}
    warnings = []
    positions = {row["id"]: n for n, row in enumerate(records)}
    linked = set()
    for row in records:
        linked.update(values(row, "evidence"))
        for previous in values(row, "supersedes"):
            revisions.setdefault(previous, []).append(
                dict(
                    by=row["id"],
                    scope=row.get("supersession_scope", "see replacement decision"),
                )
            )
        if "reviewed_through" in row:
            endpoint = row["reviewed_through"]
            if endpoint not in positions or positions[endpoint] >= positions[row["id"]]:
                raise ValueError(f"invalid review boundary: {endpoint}")
            warnings = [key for key in warnings if positions[key] > positions[endpoint]]
        if not row.get("updates"):
            warnings.append(row["id"])
        topics.update(row.get("updates", {}))
    alerts = [f"Unclassified decision: {key}" for key in reversed(warnings)]
    for path in sorted((root / "results").glob("*.json")):
        if str(path.relative_to(root)) not in linked:
            alerts.append(f"Unregistered result: {path.name}")
    current = []
    for topic, source in topics.items():
        item = by_id[source]
        if source in revisions:
            alerts.append(f"{topic}: review supersession of {source}")
        entry = dict(
            topic=topic, id=source, summary=item.get("headline", item["decision"])
        )
        if "reason" in item and "headline" not in item:
            entry["reason"] = item["reason"]
        if "measurement" in item:
            entry["measurement"] = describe_measurement(
                root, item["measurement"], versions
            )
            if "warning" in entry["measurement"]:
                alerts.append(f"{topic}: " + entry["measurement"]["warning"])
        current.append(entry)
    return dict(
        total=len(records),
        shown=len(selected),
        latest=records[-1]["id"],
        history=start,
        versions=versions,
        alerts=alerts,
        topics=current,
        supersessions=revisions,
        records=selected,
    )


def render(report, detail):
    print(f"Checked {report['total']} decisions. Latest entry {report['latest']}.")
    if report["history"]:
        print(
            "HISTORICAL lineage only. Run without an ID for current decisions."
        )
    if report["alerts"]:
        print(
            "Incomplete overview. Resolve these alerts before using recorded results as current."
        )
    for message in report["alerts"]:
        print("REVIEW:", message)
    print(
        "\nLatest recorded decisions by topic. Verify deployment and read the cited studies."
    )
    for entry in report["topics"]:
        print(f"{entry['topic']} [{entry['id']}] {entry['summary']}")
        if entry.get("reason"):
            print("  ", entry["reason"])
        measurement = entry.get("measurement", {})
        for rate in measurement.get("rates", []):
            print("  ", rate)
        if measurement.get("file"):
            print("  ", measurement["file"])
    if not report["records"]:
        return
    print("\nDecision history. Earlier entries may have been superseded.")
    for row in report["records"]:
        print(f"{row['date']}  {row['id']}  {row['decision']}")
        for change in report["supersessions"].get(row["id"], []):
            print(f"  Superseded by {change['by']} ({change['scope']})")
        if detail:
            for field in ("scope", "reason", "reopen", "evidence", "session"):
                if row.get(field):
                    print(f"  {field}: {row[field]}")


def active(report, spec):
    """Filter presentation only, after checking all decisions and evidence for drift."""
    topics = {t["topic"]: t for t in report["topics"]}
    alerts = list(report["alerts"])
    if report["latest"] != spec["decision"]:
        alerts.append("Unreviewed decision. Update project/current.json and project/state.md.")
    chosen = []
    for name in spec["topics"]:
        if name not in topics:
            alerts.append("Unknown current topic: " + name)
        elif topics[name]["id"] != spec["topics"][name]["id"]:
            alerts.append("Review the updated topic in project/current.json: " + name)
        else:
            item = topics[name]
            entry = dict(topic=name, id=item["id"], summary=spec["topics"][name]["summary"])
            if "measurement" in item:
                entry["measurement"] = item["measurement"]
            chosen.append(entry)
    return dict(report, records=[], supersessions={}, topics=chosen, alerts=alerts, shown=0)


def main():
    if str(ROOT.parent) != ACTIVE_ROOT and not os.environ.get("CODEBOX_LOCAL_CONTEXT"):
        code = relay()
        if code != 255:
            raise SystemExit(code)
        print(
            "Live evaluation history unavailable. Reading this checkout, a dated snapshot.",
            file=sys.stderr,
        )
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--history", action="store_true", help="include the full historical log")
    parser.add_argument("decision", nargs="?", help="explicit historical lineage only")
    parser.add_argument(
        "--detail",
        action="store_true",
        help="include reasons, evidence and reopening conditions",
    )
    parser.add_argument("--json", action="store_true")
    parser.add_argument(
        "--check",
        action="store_true",
        help="return nonzero if evidence requires review",
    )
    args = parser.parse_args()
    sys.path.insert(0, str(ROOT))
    from rrsi import qualification, transport

    try:
        versions = dict(
            controller=transport.version(), qualification=qualification.version()
        )
        records = json.loads((ROOT / "evaluation_decisions.json").read_text())
        report = overview(records, ROOT, versions, args.decision)
        if not args.decision and not args.history:
            report = active(report, json.loads((ROOT.parent / "project/current.json").read_text()))
    except (OSError, KeyError, TypeError, ValueError) as error:
        parser.error(str(error))
    if args.json:
        print(json.dumps(report, indent=2))
    else:
        render(report, args.detail or bool(args.decision))
    if args.check and (report["alerts"] or args.decision):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
