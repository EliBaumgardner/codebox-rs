"""Read-only shadow report for the sealed decision 89 archive. Run on the evaluator."""

import argparse
from collections import Counter
import difflib
import json
from pathlib import Path

import callrecord
import reach
from eval_suite.campaign import read
from rrsi import case_selection as selection, objectives as obj, objective_fixtures as fixtures

ARCHIVE = "c782478caa785dafc0f649ffd89ca9eec842cd84a771c8ea40a2ec3d21ef05d6"


def require(test, why):
    if not test:
        raise ValueError("invalid evidence: " + why)


def events(folder):
    steps = [json.loads(line) for line in (folder / "trace.jsonl").read_text().splitlines()]
    return list(selection.public_events([s for s in steps if s.get("source") == "agent"]))


def observed_usage(folder, skip=0):
    calls = callrecord.load(folder)[skip:]
    total = Counter()
    for r in calls:
        require(r["request_digest"] and r["reply"] and r["meter_complete"], "missing call")
        if r["free"]:
            continue
        u = r["usage"]
        require(
            all(u[k] >= 0 for k in ("fresh_input", "cached_input", "output", "seconds")), "meter"
        )
        total.update(
            fresh=u["fresh_input"],
            cached=u["cached_input"],
            output=u["output"],
            calls=1,
            seconds=u["seconds"],
            tokens=callrecord.whole(r),
        )
    return total


def archive(root):
    require(obj.digest(root / "evidence.json") == ARCHIVE, "archive revision")
    data = read(root / "evidence.json")
    for name, h in data["files"].items():
        require(obj.digest(root / name) == h, name)
    plan = read(root / "stable-parent/plan.json")
    for path, h in (
        ("stable-rig", data["verified_binary"]),
        ("operator.sha256", data["manifest"]),
        ("controller/reach.py", plan["runner"]),
        ("controller/luna/link.toml", plan["reach"]["build"]["mount_sha256"][0]),
    ):
        require(obj.digest(root / path) == h, path)
    require(
        plan["source"] == data["verified_source"] and data["cli"] == plan["cli"], "source or host"
    )
    bank = {x["key"]: x for x in read(root / "bank.json")["runs"]}
    ledger = {x["key"]: x for x in read(root / "parent/ledger.json")}
    result = read(root / "reconciled.json")
    options = read(root / "lineage.json")["generations"][0]["options"]
    legacy = reach.judge(argparse.Namespace(**options), bank, result, model=result["model"])
    decision = read(root / "decision.json")
    require(all(legacy[k] == v for k, v in decision.items()), "legacy decision")
    tasks = {t["id"]: t for t in plan["tasks"]}
    screens = []
    for folder in ("stable-unchanged", "stable-screen"):
        rows = read(root / folder / "replay.json")["rows"]
        require(len(rows) == len(bank) == 48 and {r["key"] for r in rows} == set(bank), "coverage")
        screens.append({r["key"]: r for r in rows})
    cases, selected, public, strata, charges = [], {}, {}, {}, Counter()
    rule = data["rule"]
    for key, b in bank.items():
        folder = root / "parent/trials" / key
        task = tasks[b["task"]]
        charges.update(observed_usage(folder))
        checks = events(folder)
        first = next((e for e in checks if e["after_edit"]), None)
        applicable = bool(
            first
            and first["failure"] in ("compiler", "assertion", "link", "timeout")
            and first["call"] + 1 < len(b["tokens"])
        )
        if applicable:
            selected[key] = first["failure"]
        for i, rows in enumerate(screens):
            r = rows[key]
            require(not r["error"], key)
            if i and applicable:
                at = first["call"] + 1
                require(r["at"] == at and r["unresolved"], "trigger " + key)
                old, new = [
                    read(root / sub / "trials" / key / f"request-{at}.json")
                    for sub in ("unchanged", "stable-screen")
                ]
                a, z = old.pop("prompt"), new.pop("prompt")
                diff = [
                    line
                    for line in difflib.ndiff(a.splitlines(), z.splitlines())
                    if not line.startswith("  ")
                ]
                require(
                    old == new
                    and rule["message"] in z
                    and rule["message"] not in a
                    and len(diff) == 3
                    and all(line.startswith("+ ") for line in diff),
                    "unexpected diff",
                )
            else:
                require(
                    r["at"] is None
                    and r["same_files"]
                    and r["handoff"] == ledger[key]["handoff"]
                    and r["status"] == b["status"]
                    and r["matched"] == len(b["tokens"]),
                    "complement " + key,
                )
        strata[key] = first["failure"] if first else "absent"
        cases.append(
            dict(
                key=key,
                family=task["family"],
                lineage=[task["case"]],
                split="development",
                exposed=True,
                route=data["route"],
                attempt=key,
                artifact=task["sha256"],
                observation=first,
                source=obj.digest(folder / "trace.jsonl"),
            )
        )
        # This fixed, reviewed development archive has public prompts. Never index the solution or grade.
        public[key] = (b["area"], task["prompt"])
    manifest = selection.case_manifest(
        cases,
        seed=plan["seed"],
        trigger=lambda c: c["key"] in selected,
        controls=set(bank) - set(selected),
    )
    bindings = dict(
        operator=data["manifest"],
        controller=plan["runner"],
        source=plan["source"],
        executable=data["verified_binary"],
        policy=plan["reach"]["build"]["mount_sha256"],
        worker=plan["image"],
        provider=plan["cli"],
        model=plan["model"],
        actor=data["rule"]["call"],
        capabilities=dict(seed=False, independent_tools=False),
        parser=obj.digest(Path(selection.__file__)),
        observer=obj.digest(Path(callrecord.__file__)),
        scorer=obj.digest(Path(obj.__file__)),
        index=manifest["sha256"],
        splits=plan["panel_hash"],
        schedule=plan["seed"],
        limits=[plan["token_cap"], plan["call_limit"], plan["timeout"]],
    )
    lock = obj.freeze(
        rule,
        {"profile.toml": (root / "controller/luna/link.toml").read_text()},
        {"profile.toml": (root / "candidate.toml").read_text()},
        bindings,
    )
    measures = dict(parent=charges, rule=Counter(), retry=Counter())
    observed, counts = [], Counter()
    for pair in data["pairs"]:
        key = pair["task"] + ".0.A"
        require(key in selected, "pair outside trigger")
        counts[selected[key]] += 1
        for arm, sub in (("rule", "live"), ("retry", "live/parent")):
            folder = root / sub / "trials" / key
            usage = observed_usage(folder, 1)
            require(usage["tokens"] == pair[arm]["tokens"], arm + " price")
            measures[arm].update(usage)
            checks = events(folder)
            require(
                len(checks) == 1 + pair[arm]["shell_calls"]
                and all(
                    e["failure"] == selected[key] and e["receipt"] == checks[0]["receipt"]
                    for e in checks
                ),
                "changed public failure",
            )
        observed.append(dict(family=key, parent=False, child=False))
    pending = set(result["stop"]["not_started"])
    require(pending == set(selected) - {p["family"] for p in observed}, "unstarted")
    for arm, usage in measures.items():
        require(
            all(
                usage[k] == data["spend"][arm][k]
                for k in ("fresh", "cached", "output", "calls", "tokens")
            ),
            "ledger " + arm,
        )
    require(
        result["live_tokens"] == measures["rule"]["tokens"] + measures["retry"]["tokens"],
        "live charges",
    )
    for k in ("fresh", "cached", "output", "calls", "tokens"):
        require(sum(r[k] for r in data["spend"].values()) == data["totals"][k], "total " + k)
    rankings = selection.rank(public, "failed check", plan["seed"])
    rankings["rankings"]["events"] = sorted(selected)
    timings = rankings.pop("seconds")
    metrics = selection.compare(
        rankings, {k: k in selected for k in bank}, selected, strata, len(selected)
    )
    return dict(
        legacy=data["decision"],
        retrospective_lock=lock,
        cases=manifest,
        eligible=selected,
        activation=obj.finding(len(selected), len(bank), "exact prompt replay", "exposed census"),
        behavior=data["pairs"],
        public_resolution=obj.paired_counts(observed + [dict(family=k) for k in sorted(pending)]),
        observed_by_class=dict(counts),
        unobserved=sorted(set(selected.values()) - set(counts)),
        coverage=dict(Counter(selected.values())),
        preservation="42 equivalent request, file and handoff replays",
        cost=data["totals"],
        continuation_tokens=result["live_tokens"],
        metered=measures,
        ranking=rankings,
        selectors=metrics,
        indexing_seconds=timings,
        missing=[
            "independent tool events",
            "successful recoveries",
            "compiler continuations",
            "native handoff for capped retry",
            "representative independent families",
        ],
        inheritance=False,
        status="insufficient evidence",
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    result = archive(parser.parse_args().archive)
    result["logging"] = fixtures.logging_fixture()
    result["controls"] = fixtures.controls()
    print(json.dumps(result, indent=2, sort_keys=True))


if __name__ == "__main__":
    main()
