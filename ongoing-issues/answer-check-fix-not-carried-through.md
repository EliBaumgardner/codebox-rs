# A research answer the answer check sends back is rarely corrected

**Priority:** P1. **Status:** Open. The harness now tells the person when an answer goes out unpassed; the agent still does not carry the check's fix through.

## What happens

On SequenceTree, the question "should the traversal script compiler become a module so we can reuse the components and reduce clutter" was answered by Claude Code on 2026-12-10 with "the compiler is already a module", resting on `SequenceTreeCore` being a CMake target. The owner corrected it: the target is part of this program and nothing else can reuse it, unlike `ArsNovaUI`. The project's `answer_check` tree now has an `ideaDone` node that sends back an answer calling a proposed idea already done while a gain the idea claims is not given (`fixIdeaDone`).

Six live headless turns of `codebox-rig` on the same question (2026-12-10, `claude-cli` sonnet, read-only, SequenceTree's harness flow):

- Every first draft said the compiler is already a separate module.
- Each time an `answer_check` run got as far as `ideaDone`, the node sent the draft back (3 of 3). One other run stopped at the tree's first node (`fixAnswer`), and the remaining runs never ran a complete check.
- After `fixIdeaDone`, the agent did one of three things:
  - ended the turn without a reply;
  - rewrote the gains as given in a narrower sense of the owner's words, which the check then passed;
  - ended its reply with the `run_tree` call written as `<tool_calls>[...]` text, which the driver's repair for `<invoke>` markup does not cover.

Three more live turns the same day, after SequenceTree's `.claude/CLAUDE.md` stated what the owner means by a module (a separate system like `ArsNovaUI`, with its own repository and namespace, that other programs can use):

- None of the three final answers claims the compiler is already a module in that sense.
- One run reached `fixIdeaDone`, then named both senses (reuse inside the repository is given; a module other programs use is not) and passed.
- One run still ended without a reply after its hold, with its held draft shown to the person.

So the claim came from what the agent was told the term means, and the check catches it when the agent gets the term wrong.

## What was changed

Each change names the principle it applies: an answer reaches the person only as passed, or marked as not passed.

- `flow/reply_read.rs`: `trees_that_read` maps each tree that read the reply to the action its latest run reached, where it mapped to `yes`.
- `flow/model.rs` and `flow/lane.rs`: a step's input field may set `equals`. The field is then `yes` when the value at its path equals that value, and `no` otherwise.
- SequenceTree's `tooling/treejev/flows/codebox.json`: the `answer-delivery` hold passes a reply only when `answer_check` reached `send` on it. A new Stop step, `answer-unpassed` (tree `answer_unpassed`), reports to the person when a reply released after its hold has not passed.
- `kernel_flow.rs` `keep_ending_reports`: a reply the flow held stays in the answer as before, and now goes out with the first sentence of the reason it was held.

Tests:

- `flow::reply_read::tests::a_check_that_read_the_reply_gives_the_action_it_reached`
- the new last case of `tests/flow_harness.rs` `the_reply_is_held_until_a_tree_the_agent_ran_read_it`
- the new last assertion of `tests/kernel_flow.rs`

Each fails with its source line put back.

## What would settle it

- A turn where the agent, told `fixIdeaDone`, rewrites the verdict on the owner's sense of the idea and the check passes it. The directive now says to name both senses and judge by the wider one (changed 2026-12-10; not yet seen live).
- The driver's repair covering a tool call written as `<tool_calls>` JSON text, with the live case added to its tests.
- A model that ends without a reply after a hold is sent back once more, instead of the run ending with the held draft and a note.
