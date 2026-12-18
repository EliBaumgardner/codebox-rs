"""Phase C Corpus Miner — generates the 11 locked real historical `SequenceTree` corpus entries.

Partitions strictly into:
  - `evolve/`  (5 entries): 3 commit-replay + 1 FeatureBench excision + 1 SWE-Maintain episode
  - `val/`     (3 entries): 1 commit-replay + 1 FeatureBench excision + 1 SWE-Maintain episode
  - `heldout/` (3 entries): 1 commit-replay + 1 FeatureBench excision + 1 SWE-Maintain episode (SEALED)

Also writes `eval-train/tasks/corpus_manifest.json` and `eval-train/tasks/swe_maintain_episodes.json`
with anti-tamper SHA-256 checksums for every task's `Tests/` and `CMakeLists.txt` at its pinned commit.

A commit-replay task is kept only when an empty patch fails it: its hidden tests fail on the parent
commit, or its `required_paths` / `removed_paths` do. Two commits failed that and were moved to
`tasks/unverified/`: 711fd84 (`st-replay-live-debounce`) changes only `Tests/`, which the verifier
treats as tampering and replaces with the hidden patch anyway, and b133ab6
(`st-replay-rt-pod-headers`) changes one expression and whitespace with no observable effect.
`st-replay-recent-patches` replaced the latter in `heldout/`. Its solution runs from 12e18bc to
6f3e81f rather than to 742c597, because 742c597 uses `ArsNovaUI::ContextMenu::placement`, which
only the next commit's ArsNovaUI move brings in, so 742c597 does not build on its own.
"""

from __future__ import annotations

import difflib
import hashlib
import json
import os
import subprocess
from dataclasses import asdict
from pathlib import Path
from typing import Any

from eval_suite.architecture import PairedHistoryCarrySpec
from eval_suite.functional import (
    CommitReplaySpec,
    FeatureExcisionSpec,
    scaffold_commit_replay_task,
    scaffold_feature_excision_task,
)

EVAL_TRAIN_DIR = Path(__file__).resolve().parent
TASKS_ROOT = EVAL_TRAIN_DIR / "tasks"
SEQUENCETREE_REPO = Path(os.environ.get("SEQUENCETREE_REPO", Path.home() / "Documents" / "GitHub" / "SequenceTree"))


def _git(repo: Path, *args: str) -> str:
    res = subprocess.run(
        ["git", "-C", str(repo), *args],
        capture_output=True,
        text=True,
        check=True,
    )
    return res.stdout


def _extract_hidden_test_patch(repo: Path, parent: str, solution: str) -> str:
    try:
        return _git(repo, "diff", parent, solution, "--", "Tests/")
    except subprocess.CalledProcessError:
        return ""


def _playback_patch(repo: Path, start: str, end: str) -> str:
    path = "Tests/Integration/GraphTests.cpp"
    changed = _git(repo, "diff", "--name-only", start, end, "--", "Tests/").splitlines()
    if set(changed) - {path}:
        raise ValueError("unexpected tests outside the playback fixture")
    original = _git(repo, "show", f"{start}:{path}")
    reference = _git(repo, "show", f"{end}:{path}")
    setup = "    addEveryPlaybackMechanic(processor);\n"
    if reference.count(setup) != 1:
        raise ValueError("expected a single playback parity setup")
    pinned = reference.replace(setup, setup + "\n    processor.tempoParameter.store(1.0f);\n")
    return "".join(difflib.unified_diff(
        original.splitlines(True), pinned.splitlines(True), f"a/{path}", f"b/{path}"
    ))


def _submodule_paths(repo: Path) -> list[str]:
    try:
        out = _git(repo, "config", "-f", ".gitmodules", "--get-regexp", r"submodule\..*\.path")
    except subprocess.CalledProcessError:
        return []
    return [line.split()[1] for line in out.splitlines() if line.strip()]


def _extract_solution_patch(repo: Path, parent: str, solution: str) -> str:
    """Everything the solution commit changes outside Tests/ and the submodules, as a binary-safe patch."""
    excludes = [f":(exclude){p}" for p in ["Tests", *_submodule_paths(repo)]]
    return _git(repo, "diff", "--binary", parent, solution, "--", ".", *excludes)


def _submodule_commit(repo: Path, commit: str, path: str) -> str:
    entry = _git(repo, "ls-tree", commit, "--", path).split()
    return entry[2] if entry else ""


def _extract_submodule_moves(repo: Path, parent: str, solution: str) -> dict[str, str]:
    """Each submodule the solution commit moves, mapped to the commit it pins there."""
    moves = {}
    for path in _submodule_paths(repo):
        pinned = _submodule_commit(repo, solution, path)
        if pinned and pinned != _submodule_commit(repo, parent, path):
            moves[path] = pinned
    return moves


def _read_files_at(repo: Path, commit: str, paths: list[str]) -> dict[str, str]:
    return {p: _git(repo, "show", f"{commit}:{p}") for p in paths}


def _tree_checksum(repo: Path, commit: str, paths: list[str]) -> str:
    h = hashlib.sha256()
    for p in paths:
        try:
            out = _git(repo, "ls-tree", "-r", commit, "--", p)
            h.update(out.encode("utf-8"))
        except subprocess.CalledProcessError:
            pass
    return h.hexdigest()


def build_real_corpus(repo: Path = SEQUENCETREE_REPO, tasks_root: Path = TASKS_ROOT) -> dict[str, Any]:
    replay_specs: list[CommitReplaySpec] = [
        CommitReplaySpec(
            task_id="st-replay-emitter-split",
            split="evolve",
            repo_name="SequenceTree",
            parent_commit="94b4e80",
            solution_commit="d33bace",
            problem_statement=(
                "Refactor the monolithic `Source/Core/Script/ScriptEmitter.{h,cpp}` into modular "
                "emitter classes under `Source/Core/Script/Emitter/` (`ScriptCodeWriter`, "
                "`ScriptExpressionEmitter`, `ScriptStatementEmitter`, `ScriptSymbols`, `ScriptTypes`) "
                "while keeping all script compiler and graph tests green."
            ),
            required_paths=[
                f"Source/Core/Script/Emitter/{name}.{ext}"
                for name in (
                    "ScriptCodeWriter",
                    "ScriptExpressionEmitter",
                    "ScriptStatementEmitter",
                    "ScriptSymbols",
                    "ScriptTypes",
                )
                for ext in ("h", "cpp")
            ],
            removed_paths=[
                "Source/Core/Script/ScriptEmitter.h",
                "Source/Core/Script/ScriptEmitter.cpp",
            ],
        ),
        CommitReplaySpec(
            task_id="st-replay-dispatch-split",
            split="evolve",
            repo_name="SequenceTree",
            parent_commit="dad93ea",
            solution_commit="94b4e80",
            problem_statement=(
                "Split `Source/Processor/Playback/TraversalDispatcher.{h,cpp}` into cohesive "
                "`Dispatch/` components (`FlagScheduler`, `ChordScheduler`, `CrossRootScheduler`, "
                "`NotePlan`, `TraversalDisplay`, `TraversalStepper`) without introducing any "
                "Editor-layer includes or real-time allocations. Also report late notes: when a "
                "block has more notes due than `EventManager::maxEventsPerBlock` (make it public), "
                "play the rest at the start of the next block and set a new "
                "`bool eventsDeferred` on `NoteBudget`; a block whose due notes exactly fill "
                "`maxEventsPerBlock` leaves it false. When `processBlock` plays a block that "
                "deferred notes, raise a new `std::atomic<bool> eventsDeferred` on `AudioUIBridge`."
            ),
        ),
        CommitReplaySpec(
            task_id="st-replay-prealloc-ctor",
            split="evolve",
            repo_name="SequenceTree",
            parent_commit="b133ab6",
            solution_commit="dad93ea",
            problem_statement=(
                "Refactor the traversal pre-allocation system (`TraversalPool`, `NodeRowSlab`, "
                "`NodeStateTable`) so memory pre-allocation happens during construction rather than "
                "inside a runtime function call, preserving `-fsanitize=realtime` cleanliness. "
                "The constructors take the sizes: `explicit NodeRowSlab(int capacity)` and "
                "`TraversalPool(int capacity, int rowCapacity, const TraversalRule& rule)`. Once "
                "every row is taken, further writes are dropped, the rows already held keep their "
                "values, and a count slot the table holds no row for reads as a new "
                "`NodeStateTable::limitReachedCount` (`std::numeric_limits<int>::max() - 1`), so "
                "that node behaves as if its limit were reached."
            ),
        ),
        CommitReplaySpec(
            task_id="st-replay-save-on-explicit",
            split="val",
            repo_name="SequenceTree",
            parent_commit="1480ef5",
            solution_commit="1ef2730",
            problem_statement=(
                "Write a patch to its file only when the user explicitly saves: track dirty state "
                "in `UnsavedChanges`, support Save / Save As flows, and stop `getStateInformation` "
                "from mutating the on-disk patch file. Give `PluginDocument` an "
                "`UnsavedChanges unsavedChanges` member (`Source/Processor/Document/UnsavedChanges.{h,cpp}`) "
                "with a public `std::atomic<bool> hasChanges`: it turns true after an edit to the "
                "open patch, false after the patch is saved, false as soon as `setStateInformation` "
                "accepts a saved state (before `applyRestoredState` runs), and stays false when the "
                "editor is opened. Make `SequenceTreeAudioProcessor::savePatchFile()` return "
                "`bool`, true when the file was written."
            ),
        ),
        CommitReplaySpec(
            task_id="st-replay-recent-patches",
            split="heldout",
            repo_name="SequenceTree",
            parent_commit="12e18bc",
            solution_commit="6f3e81f",
            problem_statement=(
                "Add a recent patches list to the patch selector. Create `RecentPatches` in "
                "`Source/Processor/Document/RecentPatches.{h,cpp}` with a public "
                "`juce::File listFile` (the text file the list is kept in), "
                "`static constexpr int maximumPatchCount = 6`, "
                "`void record(const juce::File& patchFile) const` and "
                "`juce::Array<juce::File> files() const`. `files()` returns the recorded patch "
                "files newest first, recording a file again moves it to the front, files that no "
                "longer exist are left out, and at most `maximumPatchCount` are kept. Give "
                "`PluginDocument` a `RecentPatches recentPatches` member, and add "
                "`void savePatchFile()` to `SequenceTreeAudioProcessor`: it writes the open patch "
                "to its file even when the patch is empty (which `getStateInformation` does not) "
                "and records the file in `document.recentPatches`. Show the recent patches in a "
                "dropdown on the patch selector, and save the open patch before leaving it."
            ),
        ),
    ]

    excision_specs: list[FeatureExcisionSpec] = [
        FeatureExcisionSpec(
            task_id="st-excise-core-traversal",
            split="evolve",
            repo_name="SequenceTree",
            base_commit="d33bace",
            excised_paths=[
                "Source/Core/Traversal/WeightedPick.h",
                "Source/Core/Traversal/NodeRowMap.cpp",
            ],
            interface_spec=(
                "Re-implement deterministic weighted child selection (`WeightedPick.h`) and "
                "node-row lookup mapping (`NodeRowMap.cpp`) with zero dynamic allocations on "
                "the audio thread and zero includes from `Processor/` or `Editor/`."
            ),
            fail_to_pass_targets=["SequenceTree_Tests"],
            pass_to_pass_targets=["SequenceTree_GraphTests"],
        ),
        FeatureExcisionSpec(
            task_id="st-excise-processor-channels",
            split="val",
            repo_name="SequenceTree",
            base_commit="d33bace",
            excised_paths=[
                "Source/Processor/Channels/AudioUIBridge.h",
                "Source/Processor/Channels/VirtualMidiOutput.cpp",
            ],
            interface_spec=(
                "Re-implement the lock-free `AudioUIBridge` FIFO interface and `VirtualMidiOutput` "
                "bridge without blocking on the audio callback or including `Editor/` headers."
            ),
            fail_to_pass_targets=["SequenceTree_Tests"],
            pass_to_pass_targets=["SequenceTree_GraphTests"],
        ),
        FeatureExcisionSpec(
            task_id="st-excise-core-script",
            split="heldout",
            repo_name="SequenceTree",
            base_commit="d33bace",
            excised_paths=[
                "Source/Core/Script/Emitter/ScriptCodeWriter.h",
                "Source/Core/Script/Emitter/ScriptCodeWriter.cpp",
            ],
            interface_spec=(
                "Re-implement `ScriptCodeWriter` for the real-time script compiler emitter under "
                "`Source/Core/Script/Emitter/` so all `ScriptCompilerTests` and `GraphTests` pass."
            ),
            fail_to_pass_targets=["SequenceTree_Tests"],
            pass_to_pass_targets=["SequenceTree_GraphTests"],
        ),
    ]

    maintain_episodes: list[tuple[str, PairedHistoryCarrySpec]] = [
        (
            "evolve",
            PairedHistoryCarrySpec(
                episode_id="st-maintain-prealloc-chain",
                task_prev_id="st-replay-prealloc-ctor",
                task_next_id="st-replay-dispatch-split",
                human_base_commit="dad93ea",
                task_next_instruction=(
                    "Follow-up maintenance episode: split the traversal dispatcher into the "
                    "Dispatch/ components on top of the constructor-time pre-allocation and compare "
                    "maintenance LOC ratio between human history (control) and agent history "
                    "(treatment)."
                ),
            ),
        ),
        (
            "val",
            PairedHistoryCarrySpec(
                episode_id="st-maintain-dispatch-chain",
                task_prev_id="st-replay-dispatch-split",
                task_next_id="st-replay-emitter-split",
                human_base_commit="94b4e80",
                task_next_instruction=(
                    "Follow-up maintenance episode: apply modular script emitter refactoring on top "
                    "of the traversal dispatcher split and measure SWE-Maintain architectural debt."
                ),
            ),
        ),
        (
            "heldout",
            PairedHistoryCarrySpec(
                episode_id="st-maintain-save-chain",
                task_prev_id="st-replay-recent-patches",
                task_next_id="st-replay-save-on-explicit",
                human_base_commit="1480ef5",
                task_next_instruction=(
                    "Sealed held-out SWE-Maintain episode: write the patch file only on an explicit "
                    "save, with Save / Save As, on top of the recent patches dropdown."
                ),
            ),
        ),
    ]

    manifest_entries: list[dict[str, Any]] = []

    for spec in replay_specs:
        hidden_patch = _extract_hidden_test_patch(repo, spec.parent_commit, spec.solution_commit)
        if spec.task_id == "st-replay-dispatch-split":
            hidden_patch = _playback_patch(repo, spec.parent_commit, spec.solution_commit)
        solution_patch = _extract_solution_patch(repo, spec.parent_commit, spec.solution_commit)
        submodule_moves = _extract_submodule_moves(repo, spec.parent_commit, spec.solution_commit)
        tdir = scaffold_commit_replay_task(
            spec,
            tasks_root,
            hidden_test_patch=hidden_patch,
            solution_patch=solution_patch,
            submodule_moves=submodule_moves,
        )
        checksum = _tree_checksum(repo, spec.parent_commit, ["Tests", "CMakeLists.txt"])
        manifest_entries.append(
            {
                "task_id": spec.task_id,
                "split": spec.split,
                "kind": "commit_replay",
                "parent_commit": spec.parent_commit,
                "solution_commit": spec.solution_commit,
                "anti_tamper_sha256": checksum,
                "has_hidden_test_patch": bool(hidden_patch.strip()),
                "path": str(tdir.relative_to(EVAL_TRAIN_DIR)),
            }
        )

    for spec in excision_specs:
        restored = _read_files_at(repo, spec.base_commit, spec.excised_paths)
        tdir = scaffold_feature_excision_task(spec, tasks_root, restored_files=restored)
        if spec.task_id == "st-excise-core-traversal":
            patch = _playback_patch(repo, spec.base_commit, spec.base_commit)
            (tdir / "tests" / "hidden_tests.patch").write_text(patch, encoding="utf-8")
        checksum = _tree_checksum(repo, spec.base_commit, ["Tests", "CMakeLists.txt"])
        manifest_entries.append(
            {
                "task_id": spec.task_id,
                "split": spec.split,
                "kind": "feature_excision",
                "base_commit": spec.base_commit,
                "excised_paths": spec.excised_paths,
                "anti_tamper_sha256": checksum,
                "path": str(tdir.relative_to(EVAL_TRAIN_DIR)),
            }
        )

    episodes_payload = []
    for split, ep in maintain_episodes:
        episodes_payload.append({"split": split, **asdict(ep)})
        manifest_entries.append(
            {
                "task_id": ep.episode_id,
                "split": split,
                "kind": "swe_maintain_episode",
                "task_prev_id": ep.task_prev_id,
                "task_next_id": ep.task_next_id,
                "human_base_commit": ep.human_base_commit,
            }
        )

    tasks_root.mkdir(parents=True, exist_ok=True)
    (tasks_root / "swe_maintain_episodes.json").write_text(
        json.dumps(episodes_payload, indent=2) + "\n", encoding="utf-8"
    )
    manifest = {
        "repo": repo.name,
        "split_counts": {
            "evolve": sum(1 for e in manifest_entries if e["split"] == "evolve"),
            "val": sum(1 for e in manifest_entries if e["split"] == "val"),
            "heldout": sum(1 for e in manifest_entries if e["split"] == "heldout"),
        },
        "tasks": manifest_entries,
    }
    (tasks_root / "corpus_manifest.json").write_text(
        json.dumps(manifest, indent=2) + "\n", encoding="utf-8"
    )
    return manifest


if __name__ == "__main__":
    m = build_real_corpus()
    print(json.dumps(m["split_counts"], indent=2))
    print(f"Mined {len(m['tasks'])} real SequenceTree evaluation entries into {TASKS_ROOT}")
