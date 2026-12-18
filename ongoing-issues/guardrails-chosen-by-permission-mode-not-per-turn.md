# Guardrails are chosen by permission mode, not per turn by the policy

- **Status:** Open, partly fixed. The owner pointed it out on 2026-12-07 ("the guard rails are supposed to be applied dynamically as well, actually look at the plans"). The same day a project's flow gained the means to choose each action's guardrails (*What is built*). Still open: no project's flow uses it yet, a project with no flow still gets the permission-mode list, and the tool tier is not built.
- **Priority:** P1. The plan's central control (the policy decides each turn's checks) is reduced to two fixed lists.
- **Confidence:** Verified for what the plans say and for what the code does (read and searched, below). Not measured: what a per-turn choice would change in behaviour.
- **Found:** 2026-12-07 at `aef581f`
- **Related:** the plan, [`../docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md`](../docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md); [`loop-hand-written-where-rig-provides.md`](loop-hand-written-where-rig-provides.md) (step 2 of its order of work); [`decision-runtime-connections-open.md`](decision-runtime-connections-open.md) (the turn tree's owed checks).

## What the plans say

- `docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md:35`, quote: "Classifies prompts into `TurnProfile(mode, active_backend, tool_tier, subagent_route, active_guardrails)`." and "guardrails and lazy `clangd` still toggle per turn."
- The same file, line 59, names the debt this replaces: "Static always-on 5-hook shell layer (`hooks.json`)".
- The policy layer owns the choice and the harness enforces it: `README.md:17`, quote: "A turn profile sets the kind of turn (chat, inquiry, analysis, code or deep), whether files may be written, whether work goes to subagents, and which guardrails are active. The harness reads the profile and enforces it."
- The plan gives the tool set the same treatment: `docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md:25`, quote: "Strips AST/refactor tools on basic chat turns and strips write tools in read-only phases."
- A project's own flow already makes the choice per turn: each action of its turn tree sets the turn's mode and names the trees it owes, and the flow's `checks` table says which actions owe each check (read in SequenceTree's flow file, 2026-12-07).

## What the code does

- The switch exists. `TurnProfile.active_guardrails` (`crates/codebox-runtime/src/profile.rs:65`) holds check names, and the loop asks `guard_active` before each check. measured: `grep -rn "guard_active" crates --include='*.rs'` shows 8 call sites in `agent_loop.rs` and `lib.rs`.
- The list is never chosen per turn. Every profile is built with `TurnProfile::default_guardrails(permission_mode)` (`profile.rs:80`), which returns one fixed list for `ReadOnly` (`reply_paths`) and one for `WorkspaceWrite` (all seven checks). measured: 9 call sites of `default_guardrails(`, in `profile.rs`, `classifier.rs:95` and `config.rs:119`; none passes anything but the permission mode.
- The only other source is a `--turn-profile` file's `active_guardrails` key (`crates/codebox-rig-adapter/src/config.rs:83`), set by hand for a trial.
- As found, the project's flow did not reach it either: `FlowTurn::policy` (`crates/codebox-rig-adapter/src/flow_gate.rs`) turned the turn tree's decision into write or read-only and called `TurnProfile::for_mode`, so the tree's action selected no guardrail. *What is built* changes this.
- Not built at all: `tool_tier` and `SessionToolRatchet`. measured: `grep -rn "SessionToolRatchet\|tool_tier\|ToolTier" crates --include='*.rs'` returns 0 lines. The tool list is built from the policy in `build_tool_definitions` (`crates/codebox-rig-adapter/src/agent_loop.rs:501`); what it varies by from one turn to the next was not traced for this entry.

## What is built (2026-12-07)

- A flow's turn step may carry `guardrails`, a list of check names per action label (`FlowStep.guardrails`, `crates/codebox-runtime/src/flow/model.rs`). An action with no entry keeps the list its write permission gives.
- Flow validation refuses a name that is not one of the checks in `GUARD_NAMES` (seven when this was built, eleven on 2026-12-14; `crates/codebox-runtime/src/profile.rs`) and a step that chooses guardrails without naming its writing actions (`crates/codebox-runtime/src/flow/validate.rs`).
- The choice travels with the turn's start (`TurnStart.guardrails`, `flow/harness.rs` `turn_decision`) and `FlowTurn::policy` puts it on the turn's profile before a `--turn-profile` override; the turn's trace records it.
- Verified by a run, now on the kernel (the loop and `tests/flow_loop.rs` were deleted 2026-12-07): `crates/codebox-rig-adapter/tests/kernel_guardrails.rs`, `the_flow_chooses_the_checks_of_each_turn_by_the_action_of_its_turn_tree`. The same shell write into `Source/` is refused on a turn whose action lists `shell_writes` and goes through on a writing turn whose action lists no check.
- `crates/codebox-runtime/tests/flow_harness.rs`, `the_flow_chooses_the_guardrails_of_each_action_and_an_unknown_name_is_refused`, covers the runtime side and the misspelt name.
- On the kernel the same choice reaches the checks: the flow plugin puts the turn tree's decision on the agent, and the guardrails plugin turns it into the turn's policy with the function the loop uses (`decided_policy`, `crates/codebox-rig-adapter/src/flow_gate.rs`). Verified in `crates/codebox-rig-adapter/tests/kernel_guardrails.rs`.
- One project's flow sets it since 2026-12-08: SequenceTree's harness flow gives each of its five writing actions the write checks with `full_gates` in place of `stop_gates`, and its own unit check `statement_grouping` ([`project-style-checks-not-run-live.md`](project-style-checks-not-run-live.md)). The five lists are the same, because in SequenceTree's own flow the steps these checks correspond to carry no condition on the turn's mode. Which checks an action switches on is a decision value: a difference between actions is measured before it is set.

## What would settle it

- Done for a project flow: the turn tree's action chooses the checks, with the test above.
- Without a project flow, the classifier's profile chooses the turn's checks.
- The tool set is chosen per turn the same way (the plan's `tool_tier`, kept from shrinking within a session).
- Done on Rig's kernel: each guardrail is a `Gate` or `Review` system that acts only on a turn whose policy switches it on (`crates/codebox-rig-adapter/src/kernel_guardrails.rs`; `tests/kernel_guardrails.rs`, `the_flow_chooses_the_checks_of_each_turn_by_the_action_of_its_turn_tree` and the on/off pairs for `shell_writes` and `orphaned_caller`).
- Which checks each action switches on is a decision value: it is taken from the project's flow and trees, and any change to it is measured.
