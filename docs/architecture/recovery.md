# Why did a repair retry or stop?

**Empty length cutoff.** [continue_local](../../crates/codebox-rig-adapter/src/kernel_recovery.rs) can start another context segment for the local coder if there is room for a tool call. The workspace, task, permissions, deadline and spend persist. A restart is part of the same attempt. [Retained reads](../../eval-train/turn_profiles/restart-reads.toml) require revalidation.

**Focused recovery.** The separate `cut_off_recovery` guard can try one focused edit after a cutoff on an unchanged, writable project with one eligible file read. Its constrained request still passes through write checks.

**Required edit.** The write-enabled C++ code path for `openai` / `coder` with a base URL can require delivery. The [local repair profile](../../eval-train/turn_profiles/required-edit.toml) requests an 804-token edit reserve. [Delivery evidence](../../crates/codebox-rig-adapter/src/kernel_required.rs) requires a changed file whose on-disk hash still matches the guarded write. Restoring the original bytes removes that evidence. The required-edit flag grants no write permission.

**Public correction.** The [worker contract](../../crates/codebox-rig-adapter/src/kernel_correction.rs) fixes eligible files, support data and checker identity. Check the failing artifact and remaining time before attributing the outcome to the model.

[Recovery tests](../../crates/codebox-rig-adapter/tests/kernel_recovery.rs), [Delivery tests](../../crates/codebox-rig-adapter/tests/required_edit.rs), [Map](../../docs/architecture/README.md)
