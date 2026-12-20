# How to trace a decision tree

A tree is a project-owned graph. A flow determines when to request a decision. The tree decides which action to return. The harness translates that action into a tool or turn outcome.

1. [Load](../../crates/codebox-runtime/src/trees/load.rs) resolves the tree ID to a JSON file and loads the graph. Check the selected root before editing a similarly named tree.
2. [Walk](../../crates/codebox-runtime/src/trees/walk.rs) follows graph steps using the supplied state and evaluator. Encapsulated traversals have their own history. Inspect the path, lowest confidence and evaluator usage when two runs disagree.
3. [Unit evaluation](../../crates/codebox-runtime/src/trees/units.rs) applies tree work to individual units. A change to the input units can change the result even when the tree file is identical.
4. [The flow](flows.md) consumes the action. Check that the selected action actually affected policy, feedback or release of the reply.

## Changing a decision

Preserve the original labeled example and a near-identical control that should take the opposite action. Freeze the selection criterion, tune only on development data, record repeat variation and score the held-back split once. For a bundled tree, inspect [the probe inventory](../../crates/codebox-rig-adapter/trees/probes/) and [structural checks](../../crates/codebox-rig-adapter/tests/bundled_trees.rs).

Use [tree parity tests](../../crates/codebox-runtime/tests/tree_parity.rs) for behavior and [flow parity tests](../../crates/codebox-runtime/tests/flow_parity.rs) for how actions compose.

[Handoff](handoff.md), [Map](README.md)
