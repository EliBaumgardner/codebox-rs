# The project's full gates have had no live run, and three unit checks are not declared

- **Status:** Open. The grouping unit check is built, tested and run live: six turns with a real model on a scratch project, 2026-12-09, each ending with the code grouped. The full gates have had no turn with a real model, and three unit checks are not declared.
- **Priority:** P2. The full gates hold a turn's ending and send text back to the model, and have not been seen in a real turn.
- **Confidence:** Verified for what is built (tests and runs below); the open points are unmeasured, not suspected faults.
- **Found:** 2026-12-08, at `899d2e5` plus the change that added the checks.
- **Related:** [`guardrails-chosen-by-permission-mode-not-per-turn.md`](guardrails-chosen-by-permission-mode-not-per-turn.md) (how a turn's checks are chosen); [`decision-runtime-connections-open.md`](decision-runtime-connections-open.md) (the flow's owed checks); [`declaration-groups-not-run-live.md`](declaration-groups-not-run-live.md) (the model that opens blank lines after an edit); [`../docs/ARCHITECTURE.md`](../docs/ARCHITECTURE.md).

## What is built

A turn that writes C++ lines is told of a fault in the project's own style rules with the edit that wrote it, and is held at its ending for what still stands, measured by the project's own tools. Each part sits in the layer whose job it is:

- **The project's flow says what is checked and when.** `unitChecks` in the flow document names a check, the command that measures its facts and the project's tree that judges them (`FlowUnitCheck`, `crates/codebox-runtime/src/flow/model.rs`). An action of the turn tree switches a check on by listing its name among the action's `guardrails`; flow validation accepts a declared check's name there and refuses a check whose tree does not load or declares no unit spec (`crates/codebox-runtime/src/flow/validate.rs`).
- **The runtime judges.** `FlowHarness::judge_units` (`crates/codebox-runtime/src/flow/harness.rs`) walks the project's tree once per fact, in-process, and returns which facts it flags, passes or is not sure of. `settle_units` walks it asking no model (`Evaluator::Local`, `crates/codebox-runtime/src/trees/evaluate.rs`): a fact a measured field settles is decided, and one whose walk reaches a node that needs a judgement is left undecided.
- **The language backend measures.** `SubprocessCodeBoxBackend::unit_facts` (`crates/codebox-cxx/src/lib.rs`) runs the measuring command over the files the turn changed and keeps the facts that stand on the turn's lines (`fact_on_lines`: the lines a fact's `statements` number, or else its `line`). `verify_build_and_gates` on the same backend runs CodeBox's `design-rules.sh` and `readability.sh` on those lines.
- **The kernel plugin tells with the edit.** `note_changes` in `crates/codebox-rig-adapter/src/kernel_guardrails.rs`, the Review system on an edit call, measures each unit check the turn's policy names on the lines that call wrote and adds the facts `settle_units` flags to the call's result (`edit_unit_findings`, `crates/codebox-rig-adapter/src/checks.rs`). An edit answers for its own lines only, so a fact is not repeated with a later edit elsewhere in the file. A fact that needs a judgement, and word of a check that could not run, wait for the turn's end.
- **The kernel plugin holds the ending.** `ask_stop_findings` in `crates/codebox-rig-adapter/src/kernel_guardrails.rs`, a Review system on Rig's kernel, holds an answered turn while `stop_findings` (`crates/codebox-rig-adapter/src/checks.rs`) runs the checks the turn's policy names: `stop_gates` (the harness's own scan of five rules), `full_gates` (the project's two gate scripts) and each declared unit check. A fact is held for once per turn, whether or not an edit's result already carried it, so the agent may fix it or judge it and say so; a check that cannot run is reported once and does not ask for a code change.
- **A turn that changes no C++ line measures nothing**, whatever its policy names, and a read-only turn names none of these checks. `full_gates` and unit checks are in no default list: a project's flow or a `--turn-profile` file switches them on.

SequenceTree's harness flow (`tooling/treejev/flows/codebox.json`, private) declares `statement_grouping` (measured by `refactor.grouping`, judged by the project's `statement_grouping` tree) and gives each of its five writing actions `full_gates` and `statement_grouping`.

## Evidence

- `cargo test --workspace`, 2026-12-09: 38 test binaries, 249 passed, 0 failed. `cargo xtask check-boundaries` passes.
- `crates/codebox-rig-adapter/tests/kernel_unit_checks.rs`: a flagged fact is in the result of the edit that wrote it and, left standing, holds the ending once; a fact fixed after the edit that told it never holds the ending; an edit answers for the lines it wrote and not for an earlier edit's; a fact on a line the turn did not change is not reported; a turn whose action does not name the check, and a turn that names it and changes nothing, never run the measuring command. Each was checked by breaking the line it guards: returning every measured fact, reporting a fact every time, running every declared check whatever the policy names, giving an edit the whole turn's lines, and leaving the unit findings out of the edit's result each fail a test.
- `crates/codebox-rig-adapter/tests/kernel_guardrails.rs`, `the_projects_full_gates_hold_a_turn_only_when_its_policy_names_them`: the same edit ends its turn under `stop_gates` and is held under `full_gates`, and the gate script is given the changed line.
- `crates/codebox-runtime/tests/flow_harness.rs`, `a_unit_check_the_flow_declares_is_a_guardrail_an_action_can_name_and_its_tree_judges_each_fact` and `settling_units_decides_what_a_measured_field_settles_and_leaves_the_rest_undecided` (which fails when settling asks the turn's evaluator); `crates/codebox-cxx/src/lib.rs`, `a_fact_stands_on_the_lines_its_statements_number_and_otherwise_on_its_own_line`.
- On SequenceTree, 2026-12-08, with the live decision model: `codebox-tree turn --root . --prompt "move the tempo control next to the grid control in the bottom bar"` gives action `code` with `full_gates` and `statement_grouping` among its guardrails; `--prompt "what is a mutex in general?"` gives action `research`, read-only, with no list from the flow.
- The real command and tree: `refactor.grouping Source/Editor/PluginEditor.h` printed 2 facts (both `splitFamily`), and `codebox-tree run statement_grouping --units` passed both at confidence 1.0 through the tree's `familyDivided` leaf.
- Planted faults, 2026-12-09, no model: SequenceTree's private `tooling/benchmarks/codebox-grouping/run.py known` plants `crowded`, `mixedTypes`, `doubleBlank` and `splitOperation` in a scratch C++ file beside the same code written to the rules. `refactor.grouping` measured 5 facts, `codebox-tree run statement_grouping --units` flagged all 5 and nothing in the clean function, and the run fails when a planted fault is removed.
- Live turns, 2026-12-09, `run.py live` on a scratch C++ project whose flow declares the check, `agy-cli` on `gemini-4-hydrogen-high`, one task (add a function with `int`, `double`, `int` locals and two kinds of call, and declare it in the header). Figures per turn are the harness's own `turns_executed` and the wall time:

  | Check | Turns | Model requests | Seconds | Told with an edit | Held at the end | Flagged facts left on the turn's lines |
  |---|---|---|---|---|---|---|
  | not named | 1 | 5 | 156.0 | 0 | 0 | 4 |
  | at the turn's end only (`b9a5850`) | 3 | 8, 8, 8 | 248.8, 245.6, 260.9 | 0 | 1, 1, 1 | 0, 0, 0 |
  | with the edit, then at the end (`33d33a5`) | 3 | 5, 5, 5 | 157.1, 159.6, 142.4 | 2, 2, 2 | 0, 0, 0 | 0, 0, 0 |

  Told at the end, the model had already answered: it edited again, ran the gates again and answered twice more. Told with the edit, it fixed both files in its next request and the ending was never held.
- What the measuring costs an edit: `refactor.grouping` took 0.09 s on `Source/Editor/PluginEditor.h` (112 lines, 2 facts), 0.12 s on `Source/Editor/Canvas/NodeCanvas.cpp` (483 lines, 6 facts) and 0.06 s on `Source/Editor/Bars/BottomBar.cpp` (162 lines, 7 facts) of SequenceTree. Of the 33 nodes of its `statement_grouping` tree, 3 ask a model (`scatteredItems`, `familyJudged`, `undividedJudged`); the rest are leaves or read a measured field.
- What the two scans cover, measured on `Source/Editor/PluginEditor.h` lines 95 to 110 and `PluginEditor.cpp` lines 1 to 80: `design-rules.sh --touched-lines` took 13.9 s and `readability.sh --touched-lines` 0.34 s; both passed. The harness's own scan (`scan_cxx_design_and_readability`, `crates/codebox-cxx/src/native_cxx.rs`) checks five rules: ternaries, comments, `inline`, function length and a reopened access section.

## What is open

- **No live run of the full gates.** Whether a real model acts on a full-gate finding, and what the 14 s of `design-rules.sh` at each ending costs a session, is not known. The live turns above named only the grouping check.
- **The live turns are one task, one model and a project that states no rules.** Whether a model told the project's grouping rules up front writes the faults at all, and how the check behaves on the three facts the tree asks a model about (`splitFamily` without a division, `undividedFamily`, `scatteredOperation`), which only the turn's end judges, is not measured.
- **Two edit calls in one reply are each measured on their own lines at the same moment**, so a fact whose statements span lines both wrote can reach both results. Not seen in the live turns.
- **Three unit checks of SequenceTree's own flow are not declared**: `lookandfeel-units` (`refactor.units`), `decomposition-units` (`refactor.decompose`) and `test-worth` (`test-units.py`). Their facts carry a `line` and no `statements`; whether `fact_on_lines` keeps the right ones for each was not checked.
- **The gate check after each edit still runs the five-rule scan** (`post_edit_checks`), so a rule only the full gates know is first reported at the turn's end. `readability.sh` took 0.34 s and could run with the edit as the unit checks now do; `design-rules.sh` at 13.9 s could not.
- **`README.md` and `AGENT_PROCEDURES.md` do not describe the two checks.** Both held another change in progress when this was written.
- **The parity fixture's copy of the grouping tree is older than the project's**: `crates/codebox-runtime/tests/fixtures/private/tree_parity/trees/statement_grouping.json` has no `splitFamily` or `undividedFamily` leaf. It is compared with runs recorded from that copy, so it is replaced together with a new recording.

## What would settle it

- The same live comparison with `full_gates` named, and with a task that writes a family the tree has to judge.
- The three remaining unit checks declared in SequenceTree's harness flow, each after its facts are run through `fact_on_lines` on a real diff.
- The time `full_gates` adds per turn measured over a session's turns, and the post-edit check given the same choice of scan if the late report costs turns.
