"""Unified modular CLI for the 3-Level / 5-Pillar `codebox-rs` Evaluation Suite.

Subcommands:
  - `mechanics`: Level 1 harness & grounding A/B benchmark (`ab_compare_flash.py`).
  - `scaffold-replay`: Level 2 generator turning any real git commit into a Harbor replay task.
  - `scaffold-excision`: Level 2 FeatureBench-style subsystem excision task generator.
  - `promote-capsule`: Phase B promoter turning a failure capsule JSON into a Harbor task,
    Promptfoo YAML assertion, or OpenTelemetry/Langfuse JSONL dataset.
  - `mine-corpus`: Phase C generator mining the 12 locked real historical `SequenceTree` tasks.
  - `mutation-oracle`: Phase C adversarial C++ mutant seeder & RT-sanitizer check.
  - `irt-decompose`: Level 2 Explanatory IRT model/scaffold/pair variance decomposition.
  - `structural`: Level 3 structural diff & cross-layer `#include` coupling analyzer.
  - `pairwise-elo`: Level 3 blind pairwise Elo computation over recorded matches.
  - `baseline-matrix`: Phase D 2x3 factorial matrix scorecard runner (`benchmark_arms.py`).
  - `rrsi`: Replay, compare selectors, freeze, plan, check-root and operate a versioned study.
  - `rrsi-realign`: Inspect development evidence or propose and evaluate bounded changes.
"""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import tempfile
from dataclasses import asdict
from pathlib import Path

from eval_suite.architecture import BlindPairwiseArena, PairwiseMatch, StructuralDiffAnalyzer
from eval_suite.capsules import (
    export_capsules_otel_jsonl,
    load_all_capsules,
    load_capsule,
    promote_capsule_to_harbor,
    promote_capsule_to_promptfoo,
)
from eval_suite.functional import (
    CommitReplaySpec,
    FeatureExcisionSpec,
    IrtObservation,
    fit_explanatory_irt,
    scaffold_commit_replay_task,
    scaffold_feature_excision_task,
)
from eval_suite.mutation_oracle import generate_cpp_mutants, verify_realtime_sanitizer_intact
from eval_suite.token_efficiency import (
    ARM_REGISTRY,
    default_models_registry,
    deserialize_trials,
    evaluate_matrix_trials,
    load_dataset_tasks,
    load_models_config,
    run_token_matrix,
    serialize_trials,
)
from eval_suite.task_pack import read_task_dirs, validate_task
from eval_suite.tool_surface import run_tool_surface_benchmark

EVAL_TRAIN_DIR = Path(__file__).resolve().parent


def parse_turn_profiles(values: list[str] | None) -> dict[str, Path]:
    if not values:
        return {}
    profiles: dict[str, Path] = {}
    for value in values:
        if "=" not in value:
            raise SystemExit(f"--turn-profile expects ARM=PATH, got {value!r}")
        arm, path = value.split("=", 1)
        arm = arm.strip()
        path = path.strip()
        if not arm or not path:
            raise SystemExit(f"--turn-profile expects ARM=PATH, got {value!r}")
        profiles[arm] = Path(path)
    return profiles


def main() -> None:
    if sys.argv[1:3] == ["rrsi", "rebuild"]:
        from guarded_rebuild import main as rebuild
        rebuild(sys.argv[3:])
        return
    if sys.argv[1:2] == ["rrsi"]:
        from rrsi.__main__ import main as recursive
        recursive(sys.argv[2:])
        return
    parser = argparse.ArgumentParser(
        prog="run_eval.py",
        description="Modular 3-Level / 5-Pillar Evaluation Suite for codebox-rs",
    )
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_base = sub.add_parser("baseline", help="Measure a frozen incumbent on development and retention")
    p_base.add_argument("--plan", type=Path, required=True)
    p_base.add_argument("--out", type=Path, required=True)

    p_cal = sub.add_parser("calibrate", help="Check evaluator discrimination before search")
    p_cal.add_argument("--plan", type=Path, required=True)
    destination = p_cal.add_mutually_exclusive_group(required=True)
    destination.add_argument("--out", type=Path)
    destination.add_argument("--preflight", action="store_true",
                             help="Check structural feasibility only, without running trials")

    p_campaign = sub.add_parser("campaign", help="Run or resume paired C++ trials and select a candidate")
    p_campaign.add_argument("--plan", type=Path, required=True)
    p_campaign.add_argument("--out", type=Path, required=True)
    p_campaign.add_argument("--confirm", type=Path, help="Private batch manifest for the locked winner only")

    p_mech = sub.add_parser("mechanics", help="Run Level 1 harness & grounding A/B benchmark")
    p_mech.add_argument("--runner", choices=["gemini", "agy"], default="agy")
    p_mech.add_argument("--model", default="Gemini 4 Hydrogen (Low)")
    p_mech.add_argument("--limit", type=int, default=3)
    p_mech.add_argument("--dry-run", action="store_true")

    p_rep = sub.add_parser("scaffold-replay", help="Scaffold a Level 2 git commit-replay Harbor task")
    p_rep.add_argument("--task-id", required=True)
    p_rep.add_argument("--split", choices=["evolve", "val", "heldout"], required=True)
    p_rep.add_argument("--repo-name", default="SequenceTree")
    p_rep.add_argument("--parent-commit", required=True)
    p_rep.add_argument("--solution-commit", required=True)
    p_rep.add_argument("--problem", required=True)

    p_exc = sub.add_parser("scaffold-excision", help="Scaffold a FeatureBench-style subsystem excision task")
    p_exc.add_argument("--task-id", required=True)
    p_exc.add_argument("--split", choices=["evolve", "val", "heldout"], required=True)
    p_exc.add_argument("--repo-name", default="SequenceTree")
    p_exc.add_argument("--base-commit", required=True)
    p_exc.add_argument("--excised-paths", nargs="+", required=True)
    p_exc.add_argument("--interface-spec", required=True)
    p_exc.add_argument("--f2p-targets", nargs="+", default=["SequenceTree_Tests"])
    p_exc.add_argument("--p2p-targets", nargs="+", default=["SequenceTree_GraphTests"])

    p_prom = sub.add_parser(
        "promote-capsule",
        help="Promote a failure capsule JSON into a Harbor task, Promptfoo YAML, or OTEL JSONL",
    )
    p_prom.add_argument("--capsule", type=Path, required=True)
    p_prom.add_argument("--target", choices=["harbor", "promptfoo", "otel"], default="harbor")
    p_prom.add_argument("--parent-commit", default=None)
    p_prom.add_argument("--out", type=Path, default=None)

    p_mine = sub.add_parser(
        "mine-corpus",
        help="Mine the 12 locked real historical SequenceTree Harbor tasks into tasks/{evolve,val,heldout}",
    )
    p_mine.add_argument(
        "--repo",
        type=Path,
        default=Path(os.environ.get("SEQUENCETREE_REPO", Path.home() / "Documents" / "GitHub" / "SequenceTree")),
    )

    p_mut = sub.add_parser(
        "mutation-oracle",
        help="Generate deterministic C++ behavioral mutants and verify -fsanitize=realtime integrity",
    )
    p_mut.add_argument("--repo", type=Path, required=True)
    p_mut.add_argument("--file", required=True, help="Relative path to C++ file inside repo")
    p_mut.add_argument("--max-mutants", type=int, default=10)

    p_irt = sub.add_parser("irt-decompose", help="Decompose model vs scaffold vs pair variance from trial JSON")
    p_irt.add_argument("--trials", type=Path, required=True)

    p_struct = sub.add_parser("structural", help="Run Level 3 structural coupling analysis on a git diff")
    p_struct.add_argument("--repo", type=Path, required=True)
    p_struct.add_argument("--rev-range", default="HEAD~1..HEAD")

    p_elo = sub.add_parser("pairwise-elo", help="Compute Level 3 blind pairwise Elo from a JSON matches file")
    p_elo.add_argument("--matches", type=Path, required=True)

    p_base = sub.add_parser("baseline-matrix", help="Run Phase D 2x3 factorial matrix scorecard")
    p_base.add_argument("--split", choices=["evolve", "val", "heldout"], default="val")
    p_base.add_argument("--repeats", type=int, default=3)
    p_base.add_argument("--trials-json", type=Path, default=None)
    p_base.add_argument("--out", type=Path, default=EVAL_TRAIN_DIR / "artifacts" / "baseline_v1.json")

    p_rrsi = sub.add_parser("rrsi-realign", help="Inspect grouped failure capsules for Phase E offline realignment")
    p_rrsi.add_argument(
        "--capsules-dir",
        type=Path,
        default=EVAL_TRAIN_DIR.parent / ".codebox" / "eval-ledger" / "capsules",
    )

    p_rrsi.add_argument("--plan", type=Path, help="Run bounded search on a campaign plan")
    p_rrsi.add_argument("--out", type=Path)
    p_rrsi.add_argument("--calibration", type=Path)
    p_rrsi.add_argument("--rounds", type=int, default=1)
    p_rrsi.add_argument("--base", default="HEAD")
    p_rrsi.add_argument("--proposer", type=Path)

    p_ts = sub.add_parser(
        "tool-surface",
        help="Run Level 1.5 tool-surface, behavioral-bias, and token-efficiency benchmark",
    )
    p_ts.add_argument(
        "--binary",
        type=Path,
        default=EVAL_TRAIN_DIR.parent / "target" / "release" / "codebox-rig",
    )
    p_ts.add_argument("--arm-name", default="codebox-rig")
    p_ts.add_argument("--provider", default="claude-cli")
    p_ts.add_argument("--model", default=None)
    p_ts.add_argument("--repeats", type=int, default=3)
    p_ts.add_argument("--out", type=Path, default=None)

    p_tm = sub.add_parser(
        "token-matrix",
        help="Run modular multi-scaffold (bare/opencode/codebox-rig) x multi-model token-efficiency matrix",
    )
    p_tm.add_argument(
        "--arms",
        nargs="+",
        default=["bare", "opencode", "codebox-rig"],
        help=f"Scaffold arms to evaluate (registered: {sorted(ARM_REGISTRY)})",
    )
    p_tm.add_argument(
        "--models",
        nargs="+",
        default=["qwen3-1.7b-local", "qwen3-4b-local", "qwen2.5-coder-7b-local"],
        help="Model names from built-in registry or --models-config",
    )
    p_tm.add_argument("--models-config", type=Path, default=None)
    p_tm.add_argument("--suite", choices=["all", "chat_triage", "tool_surface"], default="all")
    p_tm.add_argument("--dataset-json", type=Path, default=None)
    p_tm.add_argument("--task-dir", type=Path, default=None, help="Folder of task packs scored by their tests")
    p_tm.add_argument("--split", choices=["evolve", "val", "heldout", "all"], default="val")
    p_tm.add_argument("--repeats", type=int, default=3)
    p_tm.add_argument(
        "--turn-profile",
        action="append",
        default=None,
        metavar="ARM=PATH",
        help="Turn-profile TOML for one arm, e.g. codebox-rig:always=turn_profiles/always.toml (repeatable)",
    )
    p_tm.add_argument(
        "--binary",
        type=Path,
        default=EVAL_TRAIN_DIR.parent / "target" / "release" / "codebox-rig",
    )
    p_tm.add_argument("--no-proxy", action="store_true", help="Disable wire-level token proxy")
    p_tm.add_argument("--trials-json", type=Path, default=None, help="Score pre-recorded trials offline")
    p_tm.add_argument("--jobs", type=int, default=1, help="Trials to run at once")
    p_tm.add_argument("--resume", action="store_true", help="Skip trials already in <out>.trials.json and keep them")

    p_vt = sub.add_parser(
        "validate-tasks",
        help="Check every task pack: its starting workspace fails its test and its solution passes",
    )
    p_vt.add_argument("--task-dir", type=Path, required=True)
    p_vt.add_argument("--split", choices=["evolve", "val", "heldout", "all"], default="all")
    p_vt.add_argument("--out", type=Path, default=None)
    p_tm.add_argument(
        "--out",
        type=Path,
        default=EVAL_TRAIN_DIR / "artifacts" / "token_matrix_scorecard.json",
    )

    args = parser.parse_args()

    if args.cmd == "baseline":
        from eval_suite.baseline import measure
        result = measure(args.plan, args.out.resolve())
        print(json.dumps(result, indent=2))
        raise SystemExit(0 if result["complete"] else 2)

    if args.cmd == "calibrate":
        from eval_suite.calibration import calibrate, design, preflight
        from eval_suite.campaign import plan_from
        plan = plan_from(args.plan)
        if args.preflight:
            check = preflight(design(plan))
            print(json.dumps(check, indent=2))
            raise SystemExit(2 if check["reasons"] else 0)
        result = calibrate(plan, args.out.resolve())
        print(json.dumps(result, indent=2))
        raise SystemExit(0 if result["ready"] else 2)

    if args.cmd == "campaign":
        from eval_suite.campaign import run_campaign
        result = run_campaign(args.plan, args.out, args.confirm)
        print(json.dumps({k:v for k,v in result.items() if k!="comparisons"}, indent=2))
        if result.get("incomplete") or any(c.get("problems") for reports in result["comparisons"].values() for c in reports.values()):
            raise SystemExit("Incomplete evidence. See report.json.")
        return

    if args.cmd == "mechanics":
        cmd = [
            sys.executable,
            str(EVAL_TRAIN_DIR / "ab_compare_flash.py"),
            "--runner",
            args.runner,
            "--model",
            args.model,
            "--limit",
            str(args.limit),
        ]
        if args.dry_run:
            cmd.append("--dry-run")
        raise SystemExit(subprocess.run(cmd, check=False).returncode)

    if args.cmd == "scaffold-replay":
        spec = CommitReplaySpec(
            task_id=args.task_id,
            split=args.split,
            repo_name=args.repo_name,
            parent_commit=args.parent_commit,
            solution_commit=args.solution_commit,
            problem_statement=args.problem,
        )
        out = scaffold_commit_replay_task(spec, EVAL_TRAIN_DIR / "tasks")
        print(f"Scaffolded Level 2 commit-replay Harbor task at {out}")
        return

    if args.cmd == "scaffold-excision":
        spec = FeatureExcisionSpec(
            task_id=args.task_id,
            split=args.split,
            repo_name=args.repo_name,
            base_commit=args.base_commit,
            excised_paths=args.excised_paths,
            interface_spec=args.interface_spec,
            fail_to_pass_targets=args.f2p_targets,
            pass_to_pass_targets=args.p2p_targets,
        )
        out = scaffold_feature_excision_task(spec, EVAL_TRAIN_DIR / "tasks")
        print(f"Scaffolded FeatureBench excision Harbor task at {out}")
        return

    if args.cmd == "promote-capsule":
        if args.target == "otel":
            caps = load_all_capsules(args.capsule) if args.capsule.is_dir() else [load_capsule(args.capsule)]
            dest = args.out or (EVAL_TRAIN_DIR / "artifacts" / "capsules_otel.jsonl")
            out = export_capsules_otel_jsonl(caps, dest)
            print(f"Exported {len(caps)} capsule(s) to OTEL JSONL at {out}")
            return
        cap = load_capsule(args.capsule)
        if args.target == "harbor":
            out = promote_capsule_to_harbor(
                cap,
                args.out or (EVAL_TRAIN_DIR / "tasks"),
                parent_commit=args.parent_commit,
            )
            print(f"Promoted capsule `{cap.id}` -> Harbor task at {out}")
        else:
            out = promote_capsule_to_promptfoo(
                cap,
                args.out or (EVAL_TRAIN_DIR / "promptfoo" / "cases"),
            )
            print(f"Promoted capsule `{cap.id}` -> Promptfoo YAML at {out}")
        return

    if args.cmd == "mine-corpus":
        from mine_sequencetree_corpus import build_real_corpus

        manifest = build_real_corpus(repo=args.repo, tasks_root=EVAL_TRAIN_DIR / "tasks")
        print(json.dumps(manifest["split_counts"], indent=2))
        return

    if args.cmd == "mutation-oracle":
        src = (args.repo / args.file).read_text(encoding="utf-8")
        mutants = generate_cpp_mutants(src, args.file, max_mutants=args.max_mutants)
        rt_intact = verify_realtime_sanitizer_intact(args.repo / "CMakeLists.txt")
        print(
            json.dumps(
                {
                    "file": args.file,
                    "mutants_generated": len(mutants),
                    "realtime_sanitizer_intact": rt_intact,
                    "sample_mutants": [
                        {"id": m.mutant_id, "line": m.line_no, "operator": m.operator}
                        for m in mutants[:5]
                    ],
                },
                indent=2,
            )
        )
        return

    if args.cmd == "irt-decompose":
        raw = json.loads(args.trials.read_text(encoding="utf-8"))
        obs = [IrtObservation(**item) for item in raw]
        decomp = fit_explanatory_irt(obs)
        print(json.dumps(asdict(decomp), indent=2))
        return

    if args.cmd == "structural":
        diff = subprocess.run(
            ["git", "-C", str(args.repo), "diff", args.rev_range],
            capture_output=True,
            text=True,
            check=True,
        ).stdout
        metrics = StructuralDiffAnalyzer().analyze_diff(diff)
        print(json.dumps(metrics.__dict__, indent=2))
        return

    if args.cmd == "pairwise-elo":
        raw = json.loads(args.matches.read_text(encoding="utf-8"))
        matches = [PairwiseMatch(**item) for item in raw]
        ratings = BlindPairwiseArena().compute_elo(matches)
        print(json.dumps(ratings, indent=2))
        return

    if args.cmd == "baseline-matrix":
        cmd = [
            sys.executable,
            str(EVAL_TRAIN_DIR / "benchmark_arms.py"),
            "--split",
            args.split,
            "--repeats",
            str(args.repeats),
            "--out",
            str(args.out),
        ]
        if args.trials_json:
            cmd += ["--trials-json", str(args.trials_json)]
        raise SystemExit(subprocess.run(cmd, check=False).returncode)

    if args.cmd == "rrsi-realign":
        cmd = [
            sys.executable,
            str(EVAL_TRAIN_DIR / "rrsi_loop.py"),
            "--capsules-dir",
            str(args.capsules_dir),
        ]
        if args.plan:
            if not args.out:
                parser.error("search requires --out")
            cmd.extend(["--plan",str(args.plan),"--out",str(args.out),"--rounds",str(args.rounds),"--base",args.base])
            if not args.calibration:
                parser.error("search requires --calibration")
            cmd.extend(["--calibration", str(args.calibration)])
            if args.proposer:
                cmd.extend(["--proposer",str(args.proposer)])
        else:
            cmd.append("--list-groups")
        raise SystemExit(subprocess.run(cmd, check=False).returncode)

    if args.cmd == "tool-surface":
        card = run_tool_surface_benchmark(
            binary=args.binary,
            arm_name=args.arm_name,
            provider=args.provider,
            model=args.model,
            repeats=args.repeats,
        )
        rendered = json.dumps(card, indent=2)
        if args.out:
            args.out.parent.mkdir(parents=True, exist_ok=True)
            args.out.write_text(rendered + "\n", encoding="utf-8")
        print(rendered)
        return

    if args.cmd == "validate-tasks":
        results = []
        with tempfile.TemporaryDirectory(prefix="validate_tasks_") as tmp:
            for folder, meta in read_task_dirs(args.task_dir, args.split):
                result = validate_task(folder, meta, Path(tmp) / meta["task_id"])
                results.append(result)
                status = "ok     " if result["valid"] else "INVALID"
                print(f"{status} {meta['task_id']}", flush=True)
        invalid = [r for r in results if not r["valid"]]
        rendered = json.dumps({"tasks": len(results), "invalid": len(invalid), "results": results}, indent=2)
        if args.out:
            args.out.parent.mkdir(parents=True, exist_ok=True)
            args.out.write_text(rendered + "\n", encoding="utf-8")
        print(f"{len(results) - len(invalid)} of {len(results)} tasks valid")
        if invalid:
            raise SystemExit(1)
        return

    if args.cmd == "token-matrix":
        turn_profiles = parse_turn_profiles(args.turn_profile)
        if args.trials_json:
            raw = json.loads(args.trials_json.read_text(encoding="utf-8"))
            trials = deserialize_trials(raw)
        else:
            registry = (
                load_models_config(args.models_config)
                if args.models_config
                else default_models_registry()
            )
            selected_models = []
            for m_name in args.models:
                if m_name not in registry:
                    raise SystemExit(
                        f"Unknown model `{m_name}`. Available: {sorted(registry)}"
                    )
                selected_models.append(registry[m_name])
            tasks = load_dataset_tasks(
                suite=args.suite,
                split=args.split,
                dataset_json=args.dataset_json,
                task_dir=args.task_dir,
            )
            if args.jobs < 1:
                raise SystemExit("--jobs must be at least 1")
            proxy_dir = args.out.parent / "proxy_logs"
            trials_out = args.out.with_suffix(".trials.json")
            trials_out.parent.mkdir(parents=True, exist_ok=True)
            earlier = []
            if args.resume and trials_out.is_file():
                try:
                    earlier = deserialize_trials(json.loads(trials_out.read_text(encoding="utf-8")))
                except json.JSONDecodeError as exc:
                    raise SystemExit(f"--resume: {trials_out} is not valid JSON: {exc}") from exc
            skip = {(r.model_name, r.arm, r.repeat_idx, r.task_id) for r in earlier}
            done = list(earlier)

            def _on_record(rec) -> None:
                done.append(rec)
                trials_out.write_text(
                    json.dumps(serialize_trials(done), indent=2) + "\n",
                    encoding="utf-8",
                )

            trials = run_token_matrix(
                arms=args.arms,
                models=selected_models,
                tasks=tasks,
                repeats=args.repeats,
                codebox_bin=args.binary,
                use_proxy=not args.no_proxy,
                proxy_log_dir=proxy_dir,
                on_record=_on_record,
                turn_profiles=turn_profiles,
                jobs=args.jobs,
                skip=skip,
            )
            trials = earlier + trials
            trials_out.write_text(
                json.dumps(serialize_trials(trials), indent=2) + "\n", encoding="utf-8"
            )
        card = evaluate_matrix_trials(
            trials,
            split=args.split,
            repeats=args.repeats,
            suite=args.suite,
        )
        rendered = json.dumps(card, indent=2)
        args.out.parent.mkdir(parents=True, exist_ok=True)
        args.out.write_text(rendered + "\n", encoding="utf-8")
        print(rendered)
        return


if __name__ == "__main__":
    main()
