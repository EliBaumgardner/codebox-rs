"""Operator entry point. Public output excludes private trials, replies and filenames."""

import argparse
import json
from pathlib import Path
from promotion.common import read, write, fingerprint
from . import controller, evidence, planning, qualification


def operate(args):
    action = args.action
    if action == "acceptance-study":
        return qualification.acceptance_study(args)
    if action == "confirm-delivery":
        return controller.confirm_delivery(read(args.lock), args.digest, read(args.observations))
    if action == "objective-score":
        from .objectives import verify, score
        lock = read(args.lock)
        frozen = verify(lock, args.digest)
        records = read(args.observations)
        reviewed = []
        for pair in records:
            arms = {side: score(frozen["objective"], pair[side]["observer"], pair[side]["outcome"])
                    for side in ("parent", "child")}
            reviewed.append(dict(pair, **arms))
        return controller.shadow_claim(lock, args.digest, reviewed)
    if action == "objective-report":
        from objective_report import archive
        from .objective_fixtures import logging_fixture, controls
        return dict(archive(args.archive), logging=logging_fixture(), controls=controls())
    if action in ("objective-design", "objective-study"):
        from .objectives import save
        if action == "objective-design":
            lock = qualification.shadow_design()
            save(args.out, lock)
            return lock
        result = qualification.shadow_evaluate(read(args.design), args.digest)
        save(args.out, result)
        return {k: result[k] for k in ("qualified", "failed", "status")}
    if action == "refine":
        from . import refine

        return refine.run(args)
    if action == "winner-study":
        from . import winner_study

        return winner_study.run(args)
    if action == "positive-controls":
        from .positive_controls import run

        return run(args.protocol, args.inventory, args.out)
    if action == "discovery":
        from .discovery_study import run

        return run(args.phase, args.protocol, args.inventory, args.out)
    if action == "validation-study":
        from .validation_study import run

        return run(args.phase, args.protocol, args.inventory, args.out)
    if action == "luna-branches":
        from .luna_branches import run

        result = run(args.protocol, args.inventory, args.out)
        return {k: result[k] for k in ("decision", "live_search", "holds", "manifest")}
    if action == "freeze":
        from .snapshot import freeze

        return freeze(
            args.out.resolve(), args.target.resolve(), historical=args.historical
        )
    if action == "inventory":
        return evidence.inventory(args.source, args.out, args.sessions, args.capsules)
    if action == "replay":
        report = planning.replay(
            read(args.historical), read(args.inventory), read(args.paired)
        )
        write(args.out, report)
        return {k: report[k] for k in ("counts", "ready", "limitations")}
    if action == "compare-selectors":
        result = qualification.compare(args.protocol, args.out)
        return dict(
            selected=result["selected"],
            report=result["report"],
            holds={
                k: sorted(
                    v,
                    key=lambda reason: (
                        "detection" not in reason,
                        "incomplete" in reason,
                    ),
                )[:3]
                for k, v in result["failures"].items()
            },
        )
    if action == "legacy-plan":
        if read(args.study).get("version", 1) != 1:
            raise ValueError("expected a historical study")
        return controller.preflight(controller.load(args.study))
    if read(args.study).get("version") != 2:
        raise ValueError(
            "version 2 required, use legacy-plan or the frozen historical evaluator"
        )
    study = controller.load(args.study)
    check = controller.preflight(study)
    identity = fingerprint(study)
    if action == "plan":
        from .positive_controls import resolution

        check["paired_resolution"] = resolution(
            check["family_counts"]["fresh"],
            study["plan"]["repeats"],
            study["plan"]["alpha"],
            check["decisions"],
        )
        try:
            qualification.verify(Path(study["qualification"]), study)
        except (OSError, KeyError, ValueError) as exc:
            check["holds"].append(
                type(exc).__name__ if isinstance(exc, OSError) else str(exc)
            )
        return dict(
            check,
            study_digest=identity,
            allocations=[len(b) for b in study["blocks"]],
            root_evidence=(Path(study["root_check"]) / "root-check.json").is_file(),
            reservations_by_budget=study["config"]["budgets"],
        )
    out = args.out.resolve()
    if action == "run" and out.exists():
        raise ValueError("new output required, use resume")
    if action in ("resume", "confirm", "report") and not (out / "study.json").is_file():
        raise ValueError("missing frozen run")
    if action == "confirm" and (
        study["config"]["scope"] != "research" or not (out / "finalists.json").is_file()
    ):
        raise ValueError("confirmation requires locked research finalists")
    replay = action == "report"
    if replay and not (out / "result.json").is_file():
        raise ValueError("incomplete result")
    authorized = args.authorize == identity
    if not replay and not authorized and action != "check-root":
        raise ValueError("requires authorization for this study digest")
    report = controller.run_v2(
        study,
        out,
        collect=authorized and not replay,
        check_only=action == "check-root",
        replay=replay,
    )
    return {
        k: v
        for k, v in report.items()
        if k
        in (
            "decision",
            "usage",
            "holds",
            "root",
            "scope",
            "production",
            "rounds",
            "provisional_steps",
            "reason",
            "chain",
        )
    }


def record_hold(args, report):
    from time import time_ns
    from collections import Counter

    totals = {}
    pending = set()
    for event in sorted((args.out / "events").glob("*.json")):
        row = read(event)
        name = row["name"]
        if name.endswith("/reserved"):
            pending.add(name.removesuffix("/reserved"))
        if name.endswith("/receipt"):
            pending.discard(name.removesuffix("/receipt"))
            for bucket, usage in row["data"]["costs"].items():
                totals.setdefault(bucket, Counter()).update(usage)
    report.update(recorded_usage=totals, unsettled=len(pending))
    folder = args.out.parent / (args.out.name + ".holds")
    write(
        folder / f"hold-{time_ns()}.json",
        dict(report, action=args.action, study=str(args.study), output=str(args.out)),
    )


def main(argv=None):
    parser = argparse.ArgumentParser(prog="run_eval.py rrsi")
    commands = parser.add_subparsers(dest="action", required=True)
    studies = commands.add_parser("acceptance-study").add_subparsers(dest="phase",required=True)
    for phase in ("freeze","develop","qualify"):
        study = studies.add_parser(phase)
        if phase != "freeze":
            study.add_argument("design",type=Path)
            study.add_argument("digest")
            study.add_argument("--jobs",type=int,default=4)
        if phase == "qualify":
            study.add_argument("development",type=Path)
            study.add_argument("selection")
        study.add_argument("out",type=Path)
    delivery = commands.add_parser("confirm-delivery")
    delivery.add_argument("lock", type=Path)
    delivery.add_argument("digest")
    delivery.add_argument("observations", type=Path)
    scoring = commands.add_parser("objective-score")
    scoring.add_argument("lock", type=Path)
    scoring.add_argument("digest")
    scoring.add_argument("observations", type=Path)
    commands.add_parser("objective-report").add_argument("archive", type=Path)
    commands.add_parser("objective-design").add_argument("out", type=Path)
    shadow = commands.add_parser("objective-study")
    shadow.add_argument("design", type=Path)
    shadow.add_argument("digest")
    shadow.add_argument("out", type=Path)
    experiment = commands.add_parser(
        "refine", help="Offline matched recursive refinement on audited controls"
    )
    for key in ("protocol", "inventory", "manifest", "out"):
        experiment.add_argument(key, type=Path)
    experiment.add_argument(
        "--staged", action="store_true",
        help="Stop rejected offline candidates before unnecessary comparison blocks",
    )
    experiment.add_argument("--jobs", type=int, default=4)
    study = commands.add_parser(
        "winner-study",
        help="Measure individual acceptance and pooled winner decisions offline",
    )
    for key in ("protocol", "inventory", "schedule", "out"):
        study.add_argument(key, type=Path)
    study.add_argument("--jobs", type=int, default=4)
    controls = commands.add_parser(
        "positive-controls",
        help="Replay verified development controls without dispatch",
    )
    for key in ("protocol", "inventory", "out"):
        controls.add_argument(key, type=Path)
    discovery = commands.add_parser(
        "discovery", help="Offline one-finalist discovery and protection audit"
    )
    discovery.add_argument(
        "phase", choices=("freeze", "compare", "replicate", "verify")
    )
    for key in ("protocol", "inventory", "out"):
        discovery.add_argument(key, type=Path)
    validation = commands.add_parser(
        "validation-study",
        help="Offline Luna regression comparison and independent seed replication",
    )
    validation.add_argument(
        "phase", choices=("freeze", "compare", "replicate", "verify")
    )
    for key in ("protocol", "inventory", "out"):
        validation.add_argument(key, type=Path)
    branch = commands.add_parser(
        "luna-branches", help="Offline Luna Low branch and fixed-base comparison"
    )
    for key in ("protocol", "inventory", "out"):
        branch.add_argument(key, type=Path)
    freeze = commands.add_parser("freeze")
    freeze.add_argument("out", type=Path)
    freeze.add_argument("target", type=Path)
    freeze.add_argument("--historical", action="store_true")
    extract = commands.add_parser("inventory")
    extract.add_argument("source", type=Path)
    extract.add_argument("out", type=Path)
    extract.add_argument("--sessions", type=Path)
    extract.add_argument("--capsules", type=Path)
    replay = commands.add_parser("replay")
    for key in ("historical", "inventory", "paired", "out"):
        replay.add_argument(key, type=Path)
    compare = commands.add_parser("compare-selectors")
    compare.add_argument("protocol", type=Path)
    compare.add_argument("out", type=Path)
    for name in (
        "plan",
        "legacy-plan",
        "check-root",
        "run",
        "resume",
        "confirm",
        "report",
    ):
        cmd = commands.add_parser(name)
        cmd.add_argument("study", type=Path)
        if name not in ("plan", "legacy-plan"):
            cmd.add_argument("out", type=Path)
            cmd.add_argument(
                "--authorize", help="approved study digest for funded dispatch only"
            )
    args = parser.parse_args(argv)
    try:
        report = operate(args)
    except (OSError, KeyError, ValueError, TimeoutError) as exc:
        reason = str(exc) if isinstance(exc, ValueError) else type(exc).__name__
        report = dict(decision="retain", holds=[reason])
    if args.action in ("run", "resume", "confirm", "check-root") and report.get(
        "holds"
    ):
        record_hold(args, report)
    print(
        json.dumps(dict(progress=report), sort_keys=True, allow_nan=False), flush=True
    )


if __name__ == "__main__":
    main()
