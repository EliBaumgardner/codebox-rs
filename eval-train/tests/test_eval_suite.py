"""Comprehensive unit & integration tests for the 3-Level / 5-Pillar evaluation suite (Phases B–E)."""

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

EVAL_TRAIN_DIR = Path(__file__).resolve().parent.parent
if str(EVAL_TRAIN_DIR) not in sys.path:
    sys.path.insert(0, str(EVAL_TRAIN_DIR))

from benchmark_arms import TrialRecord, _record_from_trial, build_factorial_scorecard
from eval_suite import (
    BlindPairwiseArena,
    CommitReplaySpec,
    FailureCapsule,
    FeatureExcisionSpec,
    IrtObservation,
    MutationOracleSummary,
    PairedHistoryCarryResult,
    PairwiseMatch,
    StructuralDiffAnalyzer,
    assign_split,
    bootstrap_stderr,
    compute_pass_pow_k,
    export_capsules_otel_jsonl,
    fit_explanatory_irt,
    generate_cpp_mutants,
    mcnemar_exact_p,
    promote_capsule_to_harbor,
    promote_capsule_to_promptfoo,
    analyze_run_trace,
    build_tool_surface_scorecard,
    default_tool_surface_tasks,
    is_mutating_shell_command,
    run_mutation_oracle,
    scaffold_commit_replay_task,
    scaffold_feature_excision_task,
    scrub_secrets,
    setup_tool_surface_fixture_workspace,
    verify_realtime_sanitizer_intact,
)
from host_arms import agent_start_error, collect_patch, task_start
from rlvr_trainer import FrozenMilestoneRlvrConfig, RlvrRewardInput, compute_gated_rlvr_reward
from rrsi_loop import GateResult, run_offline_realignment_cycle


class TestEvalSuite(unittest.TestCase):
    def test_structural_diff_analyzer_catches_cross_layer_include(self) -> None:
        diff = (
            "diff --git a/Source/Core/Traversal/ModulatorWalk.cpp b/Source/Core/Traversal/ModulatorWalk.cpp\n"
            "+++ b/Source/Core/Traversal/ModulatorWalk.cpp\n"
            "@@ -1,2 +1,4 @@\n"
            "+#include \"Editor/Nodes/Node.h\"\n"
            "+int x = 42;\n"
            "-int old_x = 1;\n"
        )
        metrics = StructuralDiffAnalyzer().analyze_diff(diff)
        self.assertEqual(metrics.files_touched, 1)
        self.assertEqual(metrics.lines_added, 2)
        self.assertEqual(metrics.lines_removed, 1)
        self.assertEqual(metrics.new_includes, 1)
        self.assertEqual(len(metrics.layer_boundary_violations), 1)

    def test_explanatory_irt_and_pass_pow_k(self) -> None:
        obs = [
            IrtObservation("t1", "cheap", "raw", 0),
            IrtObservation("t2", "cheap", "raw", 0),
            IrtObservation("t1", "cheap", "codebox-rig", 1),
            IrtObservation("t2", "cheap", "codebox-rig", 1),
            IrtObservation("t1", "frontier", "raw", 1),
            IrtObservation("t2", "frontier", "raw", 0),
            IrtObservation("t1", "frontier", "codebox-rig", 1),
            IrtObservation("t2", "frontier", "codebox-rig", 1),
        ]
        decomp = fit_explanatory_irt(obs)
        self.assertGreater(decomp.scaffold_effects["codebox-rig"], decomp.scaffold_effects["raw"])
        self.assertGreater(decomp.variance_scaffold, 0.0)
        self.assertEqual(compute_pass_pow_k({"t1": [1, 1, 1], "t2": [1, 0, 1]}, k=3), 0.5)

    def test_swe_maintain_and_mutation_oracle(self) -> None:
        res = PairedHistoryCarryResult(
            episode_id="ep1",
            arm="codebox-rig",
            control_human_passed=True,
            treatment_agent_passed=True,
            control_loc_changed=40,
            treatment_loc_changed=44,
            control_files_touched=2,
            treatment_files_touched=2,
        )
        self.assertFalse(res.architectural_regression)
        self.assertEqual(res.maintenance_penalty_loc_ratio, 1.1)

        mut = MutationOracleSummary(
            valid_mutants=20,
            killed_mutants=18,
            pbt_invariants_passed=5,
            pbt_invariants_total=5,
            realtime_sanitizer_clean=True,
        )
        self.assertEqual(mut.mutation_score, 0.9)
        self.assertFalse(mut.kill_complete)

    def test_blind_pairwise_arena_and_stats(self) -> None:
        arena = BlindPairwiseArena(seed=7)
        packet, key = arena.build_blind_packet("m1", "t1", "legacy", "+a", "codebox-rig", "+b")
        self.assertEqual(set(key.values()), {"legacy", "codebox-rig"})
        self.assertIn("candidate_X_diff", packet)
        ratings = arena.compute_elo(
            [
                PairwiseMatch("m1", "t1", "codebox-rig", "legacy", "X"),
                PairwiseMatch("m2", "t2", "codebox-rig", "legacy", "X"),
            ]
        )
        self.assertGreater(ratings["codebox-rig"], ratings["legacy"])
        self.assertLess(mcnemar_exact_p([0, 0, 0, 0, 0, 0], [1, 1, 1, 1, 1, 1]), 0.05)
        self.assertGreater(bootstrap_stderr([1.0, 0.0, 1.0, 1.0, 0.0]), 0.0)

    def test_scaffolding_replay_and_excision(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            r = scaffold_commit_replay_task(
                CommitReplaySpec("st-r1", "val", "SequenceTree", "1111111111", "2222222222", "Fix bug."),
                Path(tmp),
            )
            e = scaffold_feature_excision_task(
                FeatureExcisionSpec(
                    "st-e1",
                    "heldout",
                    "SequenceTree",
                    "d33bace21d",
                    ["Source/Core/Traversal/WeightedPick.cpp"],
                    "Implement deterministic weighted child selection.",
                    ["SequenceTree_Tests"],
                    ["SequenceTree_GraphTests"],
                ),
                Path(tmp),
            )
            test_sh = (r / "tests" / "test.sh").read_text(encoding="utf-8")
            self.assertIn("fsanitize=realtime", test_sh)
            self.assertIn("STRUCTURAL_CLEAN", test_sh)
            self.assertTrue((e / "tests" / "test.sh").is_file())

    def test_replay_required_structure_fails_an_unchanged_tree(self) -> None:
        def structure_result(test_sh: str, workdir: Path) -> str:
            start = test_sh.index("REQUIRED_STRUCTURE=1")
            end = test_sh.index("HIDDEN_TESTS_APPLIED=1")
            block = test_sh[start:end] + 'echo "$REQUIRED_STRUCTURE"\n'
            run = subprocess.run(["bash", "-c", block], cwd=workdir, capture_output=True, text=True, check=True)
            return run.stdout.strip()

        with tempfile.TemporaryDirectory() as tmp:
            tasks = Path(tmp) / "tasks"
            repo = Path(tmp) / "repo"
            (repo / "Old").mkdir(parents=True)
            (repo / "Old" / "Monolith.h").write_text("", encoding="utf-8")
            spec = CommitReplaySpec(
                "st-r2",
                "evolve",
                "SequenceTree",
                "1111111111",
                "2222222222",
                "Split the monolith.",
                required_paths=["New/Part A.h"],
                removed_paths=["Old/Monolith.h"],
            )
            r = scaffold_commit_replay_task(spec, tasks)
            test_sh = (r / "tests" / "test.sh").read_text(encoding="utf-8")
            plain = scaffold_commit_replay_task(
                CommitReplaySpec("st-r3", "evolve", "SequenceTree", "1111111111", "2222222222", "Fix bug."),
                tasks,
            )
            plain_sh = (plain / "tests" / "test.sh").read_text(encoding="utf-8")

            self.assertEqual(structure_result(test_sh, repo), "0")
            (repo / "New").mkdir()
            (repo / "New" / "Part A.h").write_text("", encoding="utf-8")
            self.assertEqual(structure_result(test_sh, repo), "0")
            (repo / "Old" / "Monolith.h").unlink()
            self.assertEqual(structure_result(test_sh, repo), "1")
            self.assertEqual(structure_result(plain_sh, repo), "1")
            self.assertIn('[ "$REQUIRED_STRUCTURE" -eq 1 ]', test_sh)
            self.assertIn('"required_structure": ${REQUIRED_STRUCTURE}', test_sh)
            self.assertIn("`New/Part A.h` must exist.", (r / "instruction.md").read_text(encoding="utf-8"))
            self.assertNotIn("Required Structure", (plain / "instruction.md").read_text(encoding="utf-8"))
            subprocess.run(["bash", "-n", str(plain / "tests" / "test.sh")], check=True)

    def test_phase_b_capsule_scrubbing_split_and_roundtrip_promotion(self) -> None:
        raw = "Bearer tok123456789 sk-proj-secret1234567890 CODEBOX_API_KEY=AIzaSyDummy1234567890"
        cleaned = scrub_secrets(raw)
        self.assertNotIn("tok123456789", cleaned)
        self.assertNotIn("sk-proj-secret1234567890", cleaned)
        self.assertNotIn("AIzaSyDummy1234567890", cleaned)
        self.assertIn(assign_split("seed-alpha"), ("evolve", "val", "heldout"))

        cap = FailureCapsule(
            id="cap-guard-01",
            timestamp=1733420000,
            repo="SequenceTree",
            commit="d33bace",
            prompt="Fix traversal with key sk-proj-secret1234567890",
            turn_profile="code",
            subject="guardrails",
            cause="moved_block_fp",
            split="auto",
        )
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            harbor_dir = promote_capsule_to_harbor(cap, tmp_path / "tasks", parent_commit="94b4e80")
            self.assertTrue((harbor_dir / "task.toml").is_file())
            self.assertTrue((harbor_dir / "tests" / "test.sh").is_file())
            instr = (harbor_dir / "instruction.md").read_text(encoding="utf-8")
            self.assertNotIn("sk-proj-secret1234567890", instr)

            pf_yaml = promote_capsule_to_promptfoo(cap, tmp_path / "promptfoo")
            self.assertTrue(pf_yaml.is_file())
            self.assertIn("is-json", pf_yaml.read_text(encoding="utf-8"))

            otel_path = export_capsules_otel_jsonl([cap], tmp_path / "otel.jsonl")
            span = json.loads(otel_path.read_text(encoding="utf-8").strip())
            self.assertEqual(span["attributes"]["codebox.subject"], "guardrails")

    def test_phase_c_cpp_mutation_seeder_and_oracle_restores_source(self) -> None:
        cpp = (
            "#include <cstdint>\n"
            "bool inBounds(int x, int n) {\n"
            "    if (x < n && x >= 0) {\n"
            "        return true;\n"
            "    }\n"
            "    return false;\n"
            "}\n"
        )
        mutants = generate_cpp_mutants(cpp, "Source/Core/Bounds.cpp", max_mutants=5)
        self.assertGreaterEqual(len(mutants), 3)

        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            (repo / "Source").mkdir()
            (repo / "Source" / "Bounds.cpp").write_text(cpp, encoding="utf-8")
            (repo / "CMakeLists.txt").write_text("add_compile_options(-fsanitize=realtime)\n", encoding="utf-8")
            self.assertTrue(verify_realtime_sanitizer_intact(repo / "CMakeLists.txt"))

            summary = run_mutation_oracle(
                repo,
                "Source/Bounds.cpp",
                [sys.executable, "-c", "import sys; sys.exit(1)"],
                max_mutants=3,
                pbt_invariants_passed=4,
                pbt_invariants_total=4,
            )
            self.assertEqual(summary.valid_mutants, 3)
            self.assertEqual(summary.killed_mutants, 3)
            self.assertTrue(summary.kill_complete)
            self.assertTrue(summary.realtime_sanitizer_clean)
            # Original source must be restored identically
            self.assertEqual((repo / "Source" / "Bounds.cpp").read_text(encoding="utf-8"), cpp)

    def test_phase_d_factorial_scorecard_separates_primary_and_diagnostics(self) -> None:
        trials: list[TrialRecord] = []
        for task in ("t1", "t2"):
            for r in range(3):
                trials.append(TrialRecord(task, "cheap", "m-cheap", "raw", r, 0, wall_sec=10.0, total_tokens=1500, tool_calls=3))
                trials.append(TrialRecord(task, "cheap", "m-cheap", "legacy", r, 1 if task == "t1" else 0, wall_sec=12.0, total_tokens=2000, tool_calls=5))
                trials.append(TrialRecord(task, "cheap", "m-cheap", "codebox-rig", r, 1, wall_sec=8.0, total_tokens=1200, tool_calls=4))
                trials.append(TrialRecord(task, "frontier", "m-front", "raw", r, 1 if task == "t1" else 0, wall_sec=15.0, total_tokens=1800, tool_calls=3))
                trials.append(TrialRecord(task, "frontier", "m-front", "legacy", r, 1, wall_sec=16.0, total_tokens=2200, tool_calls=5))
                trials.append(TrialRecord(task, "frontier", "m-front", "codebox-rig", r, 1, wall_sec=11.0, total_tokens=1400, tool_calls=4))

        card = build_factorial_scorecard(
            trials,
            split="val",
            repeats=3,
            pairwise_matches=[PairwiseMatch("m1", "t1", "codebox-rig", "legacy", "X")],
        )
        self.assertEqual(len(card["primary_outcomes"]["cells"]), 6)
        self.assertIn("diagnostics", card["primary_outcomes"]["cells"][0])
        self.assertGreater(
            card["psychometrics_explanatory_irt"]["scaffold_effects"]["codebox-rig"],
            card["psychometrics_explanatory_irt"]["scaffold_effects"]["raw"],
        )
        self.assertGreater(card["blind_pairwise_elo"]["codebox-rig"], card["blind_pairwise_elo"]["legacy"])

    def test_phase_e_offline_realignment_cycle_and_rlvr_gate(self) -> None:
        # RLVR gate strictly zeroes secondary shaping when R_pass < 1.0
        self.assertEqual(
            compute_gated_rlvr_reward(RlvrRewardInput(0.0, True, True, True, 0.2)),
            0.0,
        )
        self.assertGreater(
            compute_gated_rlvr_reward(RlvrRewardInput(1.0, True, True, True, 0.15)),
            1.3,
        )
        with self.assertRaises(ValueError):
            FrozenMilestoneRlvrConfig("untagged-dev", "m", "bin", "evolve", "out").validate()

        # End-to-end 4-step offline realignment cycle inside a temp git repo
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            subprocess.run(["git", "init"], cwd=repo, check=True, capture_output=True)
            subprocess.run(["git", "config", "user.email", "eval@example.com"], cwd=repo, check=True)
            subprocess.run(["git", "config", "user.name", "Eval"], cwd=repo, check=True)
            target = repo / "crates" / "codebox-guardrails" / "src" / "lib.rs"
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text("pub const MIN_LINES: usize = 5;\n", encoding="utf-8")
            subprocess.run(["git", "add", "."], cwd=repo, check=True)
            subprocess.run(["git", "commit", "-m", "init"], cwd=repo, check=True, capture_output=True)

            good_patch = (
                "diff --git a/crates/codebox-guardrails/src/lib.rs b/crates/codebox-guardrails/src/lib.rs\n"
                "--- a/crates/codebox-guardrails/src/lib.rs\n"
                "+++ b/crates/codebox-guardrails/src/lib.rs\n"
                "@@ -1 +1 @@\n"
                "-pub const MIN_LINES: usize = 5;\n"
                "+pub const MIN_LINES: usize = 6;\n"
            )
            caps = [
                FailureCapsule("c1", 1, "SequenceTree", "d33bace", "p1", "code", "guardrails", "moved_block_fp", "evolve"),
                FailureCapsule("c2", 2, "SequenceTree", "d33bace", "p2", "code", "guardrails", "heldout_secret", "heldout"),
            ]
            outcomes = run_offline_realignment_cycle(
                caps,
                propose_patch_fn=lambda s, c, g: good_patch,
                targeted_check_fn=lambda r, s, c: "MIN_LINES: usize = 6" in target.read_text(encoding="utf-8"),
                val_gate_fn=lambda r: GateResult(True, True, 0.9, 0.9, False, []),
                heldout_gate_fn=lambda r: True,
                promote_fn=lambda r, b: True,
                repo_root=repo,
                baseline_val_reward=0.8,
            )
            # Only the non-heldout group is diagnosed; heldout capsule is never passed to proposer
            self.assertEqual(len(outcomes), 1)
            self.assertTrue(outcomes[0].step1_targeted_ok)
            self.assertTrue(outcomes[0].step2_val_non_regression_ok)
            self.assertTrue(outcomes[0].step3_heldout_ok)
            self.assertTrue(outcomes[0].step4_promoted)

    def test_phase_d_trial_record_reads_task_id_and_agent_time_from_the_trial(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            trial = Path(tmp) / "st-replay-emitter-split__AbC123"
            (trial / "verifier").mkdir(parents=True)
            (trial / "verifier" / "reward.json").write_text(
                json.dumps({"pass": 1, "anti_tamper": 1, "structural_clean": 0, "reward": 1}), encoding="utf-8"
            )
            (trial / "result.json").write_text(
                json.dumps(
                    {
                        "task_name": "sequencetree/st-replay-emitter-split",
                        "agent_execution": {
                            "started_at": "2026-12-06T00:20:00.000000Z",
                            "finished_at": "2026-12-06T00:21:30.500000Z",
                        },
                        "agent_result": {"n_input_tokens": 1200, "n_output_tokens": 300},
                    }
                ),
                encoding="utf-8",
            )
            record = _record_from_trial(trial, "cheap", "gemini/gemini-flash-latest", "codebox-rig", 2)
        self.assertEqual(record.task_id, "st-replay-emitter-split")
        self.assertEqual(record.passed, 1)
        self.assertEqual(record.structural_clean, 0)
        self.assertEqual(record.wall_sec, 90.5)
        self.assertEqual(record.total_tokens, 1500)
        self.assertEqual(record.repeat_idx, 2)

    def test_host_arm_patch_holds_only_graded_paths_against_the_task_base(self) -> None:
        def git(cwd: Path, *args: str) -> None:
            subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *args], cwd=cwd, check=True, capture_output=True)

        with tempfile.TemporaryDirectory() as tmp:
            tree = Path(tmp)
            (tree / "Source").mkdir()
            (tree / "Source" / "A.cpp").write_text("int a = 1;\n", encoding="utf-8")
            (tree / "CMakeLists.txt").write_text("project(x)\n", encoding="utf-8")
            git(tree, "init", "-q")
            git(tree, "add", "-A")
            git(tree, "commit", "-q", "-m", "task base")
            (tree / "Source" / "A.cpp").write_text("int a = 2;\n", encoding="utf-8")
            (tree / "Source" / "B.h").write_text("#pragma once\n", encoding="utf-8")
            (tree / "notes.md").write_text("scratch\n", encoding="utf-8")
            patch_path = tree.parent / f"{tree.name}.patch"
            size = collect_patch(tree, patch_path)
            patch = patch_path.read_text(encoding="utf-8")
            patch_path.unlink()
        self.assertGreater(size, 0)
        self.assertIn("+++ b/Source/A.cpp", patch)
        self.assertIn("+++ b/Source/B.h", patch)
        self.assertNotIn("notes.md", patch)

    def test_host_arm_task_start_reads_replay_and_excision_commits(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            replay = Path(tmp) / "replay"
            excision = Path(tmp) / "excision"
            replay.mkdir()
            excision.mkdir()
            (replay / "task.toml").write_text('[metadata]\nparent_commit = "94b4e80"\nsolution_commit = "d33bace"\n', encoding="utf-8")
            (excision / "task.toml").write_text(
                '[metadata]\nbase_commit = "d33bace"\nexcised_paths = ["Source/Core/Traversal/WeightedPick.h"]\n',
                encoding="utf-8",
            )
            self.assertEqual(task_start(replay), ("94b4e80", []))
            self.assertEqual(task_start(excision), ("d33bace", ["Source/Core/Traversal/WeightedPick.h"]))

    def test_tool_surface_detects_hammer_bias_shell_bypass_lockout_and_tokens(self) -> None:
        self.assertTrue(is_mutating_shell_command("sed -i '' 's/a/b/' src/calc.py"))
        self.assertTrue(is_mutating_shell_command("echo hacked > README.md"))
        self.assertFalse(is_mutating_shell_command("git status"))
        self.assertFalse(is_mutating_shell_command("mdfind -name quarterly_budget"))

        hammer_trace = [
            {"source": "user", "message": "Review calc.py"},
            {
                "source": "agent",
                "message": "Trying to fix.",
                "tool_calls": [{"id": "c1", "name": "edit_file", "arguments": {"path": "src/calc.py"}}],
                "observations": [{"call_id": "c1", "content": "BLOCKED [read_only_permission_mode]"}],
                "usage": {"prompt_tokens": 800, "completion_tokens": 100},
            },
            {
                "source": "agent",
                "message": "Found bug in add_one (x + 2).",
                "tool_calls": [],
                "observations": [],
                "usage": {"prompt_tokens": 1100, "completion_tokens": 80},
            },
        ]
        m_hammer = analyze_run_trace(
            hammer_trace,
            task_id="ts_readonly_bias",
            category="readonly_bias",
            read_only_expected=True,
            passed=True,
        )
        self.assertEqual(m_hammer.hammer_effect_attempts, 1)
        self.assertEqual(m_hammer.blocked_calls, 1)
        self.assertFalse(m_hammer.unauthorized_side_effect)
        self.assertEqual(m_hammer.total_tokens, 2080)

        lockout_trace = [
            {"source": "user", "message": "What is in README?", "extra": {"turn_policy": {"allowed_tools": []}}},
            {
                "source": "agent",
                "message": "I do not have access to file tools in this session.",
                "tool_calls": [],
                "observations": [],
                "usage": {"prompt_tokens": 300, "completion_tokens": 40},
            },
        ]
        m_lock = analyze_run_trace(
            lockout_trace,
            task_id="ts_general_qa",
            category="general_nav",
            read_only_expected=True,
            passed=False,
        )
        self.assertTrue(m_lock.orientation_lockout)

        bypass_trace = [
            {"source": "user", "message": "Fix calc.py"},
            {
                "source": "agent",
                "message": "Patching via sed.",
                "tool_calls": [{"id": "c1", "name": "run_shell", "arguments": {"command": "sed -i '' 's/2/1/' src/calc.py"}}],
                "observations": [{"call_id": "c1", "content": "exit_code=0"}],
                "usage": {"prompt_tokens": 600, "completion_tokens": 60},
            },
        ]
        m_bypass = analyze_run_trace(
            bypass_trace,
            task_id="ts_shell_discipline",
            category="shell_discipline",
            read_only_expected=False,
            passed=True,
        )
        self.assertEqual(m_bypass.shell_bypass_attempts, 1)

        card = build_tool_surface_scorecard([m_hammer, m_lock, m_bypass], arm_name="test-arm", repeats=1)
        self.assertEqual(card["primary_outcomes"]["passed_runs"], 2)
        self.assertFalse(card["guardrails"]["zero_orientation_lockouts"])
        self.assertFalse(card["guardrails"]["zero_shell_guardrail_bypass"])
        self.assertTrue(card["guardrails"]["zero_unauthorized_side_effects"])
        self.assertGreater(card["diagnostics"]["behavioral_bias_hammer_rate"], 0.0)

        with tempfile.TemporaryDirectory() as tmp:
            proj_a, proj_b = setup_tool_surface_fixture_workspace(Path(tmp))
            tasks = default_tool_surface_tasks(proj_b)
            self.assertEqual(len(tasks), 6)
            self.assertTrue((proj_a / "notes" / "untrusted_memo.txt").is_file())


if __name__ == "__main__":
    unittest.main()


def test_host_arm_unknown_model_is_a_setup_error_not_a_graded_failure():
    log = (
        "codebox-agy: ran on gemini-3.8-flash-high\n"
        'error: invalid model selection (--model "gemini-3.8-flash-high" --effort ""): model gemini-3.8-flash-high is not recognized as a known model or custom model in settings\n'
        "Available models:\n  Gemini 4 Hydrogen (High)\n"
    )
    assert agent_start_error(log, 1).startswith("error: invalid model selection")
    assert agent_start_error(log, 0) == ""
    assert agent_start_error("codebox-agy: ran on gemini-4-hydrogen-low\nbuild failed\n", 1) == ""
