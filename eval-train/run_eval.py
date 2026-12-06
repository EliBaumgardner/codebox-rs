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
  - `rrsi-realign`: Phase E offline realignment capsule triage & 4-step runner (`rrsi_loop.py`).
"""

from __future__ import annotations

import argparse
import json
import subprocess
import sys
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
from eval_suite.tool_surface import run_tool_surface_benchmark

EVAL_TRAIN_DIR = Path(__file__).resolve().parent


def main() -> None:
    parser = argparse.ArgumentParser(
        prog="run_eval.py",
        description="Modular 3-Level / 5-Pillar Evaluation Suite for codebox-rs",
    )
    sub = parser.add_subparsers(dest="cmd", required=True)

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
        default=Path("/Users/elibaumgardner/Documents/GitHub/SequenceTree"),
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

    args = parser.parse_args()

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
            "--list-groups",
        ]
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


if __name__ == "__main__":
    main()
