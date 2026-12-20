# Six stages for one engineering change

[build_outer_workflow](../../crates/codebox-runtime/src/workflow.rs) orders Analyze, Review, Second Opinion, Propose, Implement and Verify. Propose pauses for human approval. Approving an implementation leaves the release decision separate.

[ModelStageRunner](../../crates/codebox-rig-adapter/src/workflow_runner.rs) starts each model stage with fresh model state. The second opinion has no shared CLI resume history. Read-only stages can inspect the repository. Implementation runs with writes and captures changed lines. Verify runs native gates on changed C++ lines. If there are no eligible lines it can report a pass with nothing to gate. Check the diff and stage text before claiming a repair.

The [JSON store](../../crates/codebox-runtime/src/storage.rs) saves workflow sessions under `.codebox/workflows/`. It sanitizes the session ID for the filename and rejects an incoming version older than the stored one. If recovery reports a conflict, identify the writer and inspect the checkpoint before resuming.

Inspect `codebox-rig workflow status --run-id "$ID"` and the stage traces under `.codebox/workflows/<run_id>-traces/`. A status query reads the checkpoint without running a model stage. Starting or resuming a workflow can invoke a provider.

[Workflow tests](../../crates/codebox-rig-adapter/tests/kernel_workflow.rs), [Turn-level policy](policy.md), [Search controller](evaluator.md), [Map](README.md)
