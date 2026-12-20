# What prevents an edit from reaching disk?

[GuardrailsPlugin](../../crates/codebox-rig-adapter/src/kernel_guardrails.rs) runs checks at distinct points. Use the first failed point to identify the problem.

| Point | Input and possible outcome |
|---|---|
| Shell gate | Command text, working directory and protected roots. [Shell-write checks](../../crates/codebox-guardrails/src/shell_writes.rs) can reject attempts to write through shell syntax. |
| File preview | Before and proposed file contents. Check permission and delegated ownership, moved blocks, remaining callers and optional header linkage. A refusal leaves the proposed change unapplied. |
| Refactoring | A mutating refactor operation requires write permission even when its tool is visible in read-only mode. |
| Post-edit | Actual changed-file facts and the lines affected. Findings can be returned after the edit has already landed. |
| Stop | Changed C++ lines accumulated across the turn, configured unit checks and cited paths in the answer. |

[TurnProfile::default_guardrails](../../crates/codebox-runtime/src/profile.rs) enables reply-path checks for read-only turns. The write defaults also enable moved-block, orphaned-caller, delegation, shell-write, post-edit and stop checks. The [Luna link profile](../../eval-train/luna/link.toml) explicitly adds header linkage. Check the effective profile before expecting it.

**Example.** A tool returns a design finding after an edit. Read the changed file before retrying. Reapplying the same edit to an already changed file can create a second failure.

[Guardrail tests](../../crates/codebox-rig-adapter/tests/kernel_guardrails.rs), [C++ gates](cpp.md), [Handoff](handoff.md), [Map](README.md)
