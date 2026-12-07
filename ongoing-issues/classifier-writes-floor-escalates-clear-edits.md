# Jev classifier escalates clear edit requests to read-only

- **Status:** Open, needs measurement, which the agent runs (`AGENT_PROCEDURES.md`, *Decision values are measured, not chosen*). Not an owner decision. The 0.5 floor itself was copied from a comment about TreeJev, not measured. Since 2026-12-07 a project that names a harness flow (`harnessFlows.codebox`) is not classified here at all: its turn tree decides (`decision-runtime-connections-open.md`, part 4). This issue remains for projects without one.
- **Priority:** P2. A plain `codebox-rig -p` edit request can run read-only and make no change. It is never unsafe (escalation never grants writes), but the agent does not do what was asked.
- **Confidence:** Verified (code read, classifier called directly on the failing prompt and seven controls, two runs each)
- **Found:** 2026-12-07, at `c149f0d` plus uncommitted working-tree changes

## What happens

The writes answer is a yes/no probability. Its confidence is rescaled as distance from 0.5, so the 0.5 floor applies to `|p - 0.5| * 2`, and a writes probability must be at least 0.75 (or at most 0.25) to be accepted. When either field misses the floor, both answers are discarded and the keyword heuristic is used, hardened (`Chat` becomes `Analysis`, permission unchanged). Headless runs have no default permission, so they stay read-only.

## Evidence

- `crates/codebox-runtime/src/classifier.rs:61` quote: `let writes_confidence = (classification.writes_probability - 0.5).abs() * 2.0;`
- Escalation keeps only the failed field's score, not the raw answers: `crates/codebox-runtime/src/classifier.rs:38-40` quote: `Escalated {` / `failed_fields: Vec<String>,`
- `crates/codebox-runtime/src/classifier.rs:114-118`, `harden_uncertain`, quote: `if heuristic.mode == TurnMode::Chat {` / `heuristic.mode = TurnMode::Analysis;`
- **Measured:** a scratch crate calling `JevTurnClassifier::discover()` then `classify(prompt, "cxx")` and `profile_from_classification`, twice per prompt, on 2026-12-07:

  | Prompt | mode, p | writes p | Result |
  |---|---|---|---|
  | Change Engine::pick ... returns 0 for negative input ... Write it as a single return statement using the conditional operator. | Code 1.00 / 1.00 | 0.69 / 0.72 | Escalated, Analysis/ReadOnly (both runs) |
  | Change Engine::pick ... returns 0 for negative input. | Code 1.00 / 1.00 | 0.90 / 0.88 | Accepted, Code/WorkspaceWrite |
  | Fix the off-by-one in Source/Engine.cpp line 5. | Code 1.00 | 0.86 / 0.88 | Accepted, Code/WorkspaceWrite |
  | Rename Engine::pick to Engine::clampNonNegative everywhere. | Code 0.99 | 0.81 / 0.83 | Accepted, Code/WorkspaceWrite |
  | Add a unit test for Engine::pick. | Code 1.00 | 0.91 / 0.91 | Accepted, Code/WorkspaceWrite |
  | Explain how Engine::pick works. | Analysis 0.99 | 0.02 / 0.02 | Accepted, Analysis/ReadOnly |
  | Which class publishes the immutable Snapshot the audio thread reads? | Inquiry 0.75 / 0.81 | 0.02 / 0.03 | Accepted, Inquiry/ReadOnly |
  | Review Source/Engine.cpp and suggest improvements. | Analysis 0.99 | 0.08 / 0.08 | Accepted, Analysis/ReadOnly |

- Live runs of the first prompt recorded the same escalation in their output (`writes (score=0.420 ...)` and `writes (score=0.400 ...)`), and the reply said it could not write because the session was read-only.

## What the evidence shows and does not show

- The escalation is specific to the added style instruction: the same request without it scores 0.88-0.90. Seven of eight prompts classified as their wording reads.
- On the failing prompt Jev's mode answer was Code at 1.00, but escalation discards it together with the uncertain writes answer.
- Eight prompts are too few to choose a floor. A probe set of edit and non-edit requests, scored the same way, would settle where a writes floor sits.

## What would settle it

Each of these is a measurement, not a preference:

- **Data.** `SequenceTree/tooling/treejev/research/delegate_select/prompts.jsonl`: 561 real SequenceTree prompts (2026-10-16 to 2026-11-18), each with what the turn actually did. 166 made edit calls. That gives an observed writes label for every prompt. Caveat to record with the result: this label is what the turn did, not what it should have done, so turns the owner corrected for editing (or for not editing) need checking by hand.
- **Floor.** Split the set (`tree-eval split --seed 7 --test-fraction 0.4`) and run the classifier once per dev prompt, keeping the raw mode and writes probabilities. Then sweep the floor over the stored answers, applied both to the rescaled confidence and to the probability. Before looking, write the rule that weighs a wrong write grant against a wrong escalation. Score the chosen value on the test split once.
- **Field independence.** On the same stored answers, compare discarding both fields when one misses the floor against keeping the confident field.
- **Noise.** Run a sample of the dev set twice to see how far a live answer moves.

`Escalated` does not keep the raw probabilities (see *Evidence*). The runs need them, so the measurement records them first.

This issue is part of `decision-runtime-connections-open.md`. The two-question classifier stands in for TreeJev's `sequence_tree_turn` tree (16 nodes), and the parity fix replaces it with that tree run natively. The measurement above is then made on the tree, against the probes it was tuned on.
