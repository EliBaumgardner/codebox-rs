# Walkthrough of a failed public check

A worker edits a header and runs `sh check.sh`. The shell reports a failing assertion. To find out what changed, follow one attempt across five boundaries.

1. **Policy.** Check that [the turn](../../docs/architecture/policy.md) could write, and compare the effective guard list with the expected profile.
2. **Effect.** Join the edit to its result. Verify the changed bytes independently. A blocked request is still a request and can appear in history.
3. **Trigger.** [situation](../../crates/codebox-rig-adapter/src/kernel_situation.rs) looks for answered edits and a later shell call containing `check.sh`. The latest check distinguishes failure from a pass. A post-edit marker distinguishes a pass with findings from a clean pass. `rule_for` compares the situation before the last assistant reply. Repeating the same situation need not inject another instruction.
4. **Response.** Compare the two next requests, their subsequent edits and the check on the final artifact. A changed message proves activation. Another edit proves activity.
5. **Benefit.** Inspect [the independent grade](../../docs/architecture/grading.md) and native handoff. Preserve any missing observation.

In the [recorded comparison](../../docs/evidence/luna.md), both observed candidates edited again and neither resolved the assertion. That distinction explains why the rule stayed out of the parent.

[Replay contract](../../docs/architecture/reach.md), [Map](../../docs/architecture/README.md)
