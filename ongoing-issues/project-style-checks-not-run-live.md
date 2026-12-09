# The project's style checks at a turn's end have had no live run, and three unit checks are not declared

- **Status:** Open. Built and tested with a scripted model and stub commands; the real command and the real tree were run by hand on one file; no turn with a real model yet.
- **Priority:** P2. Both checks hold a turn's ending and send text back to the model, and neither has been seen in a real turn.
- **Confidence:** Verified for what is built (tests and runs below); the open points are unmeasured, not suspected faults.
- **Found:** 2026-12-08, at `899d2e5` plus the change that added the checks.
- **Related:** [`guardrails-chosen-by-permission-mode-not-per-turn.md`](guardrails-chosen-by-permission-mode-not-per-turn.md) (how a turn's checks are chosen); [`decision-runtime-connections-open.md`](decision-runtime-connections-open.md) (the flow's owed checks); [`declaration-groups-not-run-live.md`](declaration-groups-not-run-live.md) (the model that opens blank lines after an edit); [`../docs/ARCHITECTURE.md`](../docs/ARCHITECTURE.md).

## What is built

A turn that changed C++ lines is held at its ending until the code meets the project's own style rules, measured by the project's own tools. Each part sits in the layer whose job it is:

- **The project's flow says what is checked and when.** `unitChecks` in the flow document names a check, the command that measures its facts and the project's tree that judges them (`FlowUnitCheck`, `crates/codebox-runtime/src/flow/model.rs`). An action of the turn tree switches a check on by listing its name among the action's `guardrails`; flow validation accepts a declared check's name there and refuses a check whose tree does not load or declares no unit spec (`crates/codebox-runtime/src/flow/validate.rs`).
- **The runtime judges.** `FlowHarness::judge_units` (`crates/codebox-runtime/src/flow/harness.rs`) walks the project's tree once per fact, in-process, and returns which facts it flags, passes or is not sure of.
- **The language backend measures.** `SubprocessCodeBoxBackend::unit_facts` (`crates/codebox-cxx/src/lib.rs`) runs the measuring command over the files the turn changed and keeps the facts that stand on the turn's lines (`fact_on_lines`: the lines a fact's `statements` number, or else its `line`). `verify_build_and_gates` on the same backend runs CodeBox's `design-rules.sh` and `readability.sh` on those lines.
- **The kernel plugin holds the ending.** `ask_stop_findings` in `crates/codebox-rig-adapter/src/kernel_guardrails.rs`, a Review system on Rig's kernel, holds an answered turn while `stop_findings` (`crates/codebox-rig-adapter/src/checks.rs`) runs the checks the turn's policy names: `stop_gates` (the harness's own scan of five rules), `full_gates` (the project's two gate scripts) and each declared unit check. A fact is reported once per turn, so the agent may fix it or judge it and say so; a check that cannot run is reported once and does not ask for a code change.
- **A turn that changes no C++ line measures nothing**, whatever its policy names, and a read-only turn names none of these checks. `full_gates` and unit checks are in no default list: a project's flow or a `--turn-profile` file switches them on.

SequenceTree's harness flow (`tooling/treejev/flows/codebox.json`, private) declares `statement_grouping` (measured by `refactor.grouping`, judged by the project's `statement_grouping` tree) and gives each of its five writing actions `full_gates` and `statement_grouping`.

## Evidence

- `cargo test --workspace`, 2026-12-08: 38 test binaries, 246 passed, 0 failed. `cargo xtask check-boundaries` passes.
- `crates/codebox-rig-adapter/tests/kernel_unit_checks.rs`: a flagged fact on a changed line holds the ending once; a fact on a line the turn did not change is not reported; a turn whose action does not name the check, and a turn that names it and changes nothing, never run the measuring command. Each was checked by breaking the line it guards: returning every measured fact, reporting a fact every time, and running every declared check whatever the policy names each fail a test.
- `crates/codebox-rig-adapter/tests/kernel_guardrails.rs`, `the_projects_full_gates_hold_a_turn_only_when_its_policy_names_them`: the same edit ends its turn under `stop_gates` and is held under `full_gates`, and the gate script is given the changed line.
- `crates/codebox-runtime/tests/flow_harness.rs`, `a_unit_check_the_flow_declares_is_a_guardrail_an_action_can_name_and_its_tree_judges_each_fact`; `crates/codebox-cxx/src/lib.rs`, `a_fact_stands_on_the_lines_its_statements_number_and_otherwise_on_its_own_line`.
- On SequenceTree, 2026-12-08, with the live decision model: `codebox-tree turn --root . --prompt "move the tempo control next to the grid control in the bottom bar"` gives action `code` with `full_gates` and `statement_grouping` among its guardrails; `--prompt "what is a mutex in general?"` gives action `research`, read-only, with no list from the flow.
- The real command and tree: `refactor.grouping Source/Editor/PluginEditor.h` printed 2 facts (both `splitFamily`), and `codebox-tree run statement_grouping --units` passed both at confidence 1.0 through the tree's `familyDivided` leaf.
- What the two scans cover, measured on `Source/Editor/PluginEditor.h` lines 95 to 110 and `PluginEditor.cpp` lines 1 to 80: `design-rules.sh --touched-lines` took 13.9 s and `readability.sh --touched-lines` 0.34 s; both passed. The harness's own scan (`scan_cxx_design_and_readability`, `crates/codebox-cxx/src/native_cxx.rs`) checks five rules: ternaries, comments, `inline`, function length and a reopened access section.

## What is open

- **No live run.** Whether a real model acts on a `[UNIT_CHECK]` or a full-gate finding, and what the 14 s of `design-rules.sh` at each ending costs a session, is not known.
- **Three unit checks of SequenceTree's own flow are not declared**: `lookandfeel-units` (`refactor.units`), `decomposition-units` (`refactor.decompose`) and `test-worth` (`test-units.py`). Their facts carry a `line` and no `statements`; whether `fact_on_lines` keeps the right ones for each was not checked.
- **The check after each edit still runs the five-rule scan** (`post_edit_checks`), so a rule only the full gates know is first reported at the turn's end.
- **`README.md` and `AGENT_PROCEDURES.md` do not describe the two checks.** Both held another change in progress when this was written.
- **The parity fixture's copy of the grouping tree is older than the project's**: `crates/codebox-runtime/tests/fixtures/private/tree_parity/trees/statement_grouping.json` has no `splitFamily` or `undividedFamily` leaf. It is compared with runs recorded from that copy, so it is replaced together with a new recording.

## What would settle it

- A live run on a scratch C++ project with a trace: a prompt that writes two crowded statements, with the checks on and off, comparing the file on disk, the finding the model saw and its next step.
- The three remaining unit checks declared in SequenceTree's harness flow, each after its facts are run through `fact_on_lines` on a real diff.
- The time `full_gates` adds per turn measured over a session's turns, and the post-edit check given the same choice of scan if the late report costs turns.
