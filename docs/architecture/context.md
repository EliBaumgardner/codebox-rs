# Which copy of history changed?

| Mechanism | Scope | What to inspect |
|---|---|---|
| Repository directives | Current system prompt | [ProjectDirectives](../../crates/codebox-rig-adapter/src/directives.rs) reads repository instructions within a 64 KiB budget. [DirectivesPlugin](../../crates/codebox-rig-adapter/src/kernel_directives.rs) refreshes the section when the agent moves. |
| Compaction | History carried to another turn | [compact_messages_if_needed](../../crates/codebox-rig-adapter/src/compaction.rs) compares observed and estimated size, tries masking older tool results, then keeps recent whole exchanges with a checkpoint if needed. |
| Request fitting | Outgoing request | Apply [local limits](limits.md) before removing duplicate reads. |
| Duplicate reads | Outgoing copy only | [Read references](../../crates/codebox-rig-adapter/src/read_references.rs) replace a later identical whole-file read only when the earlier copy survives and the reference saves space. |
| Cache request | API generation options | [SessionCache](../../crates/codebox-rig-adapter/src/kernel_cache.rs) supplies a session key and retention intent where supported. CLI and bridge drivers manage their own caching. |

A range read, error, intervening write or changed hash can prevent a reference. Check the actual request and `read_savings`. After compaction, [InteractiveSession](../../crates/codebox-rig-adapter/src/lib.rs) resets CLI continuity so the next request can carry the new history.

[Read tests](../../crates/codebox-rig-adapter/tests/duplicate_reads.rs), [Cache tests](../../crates/codebox-rig-adapter/tests/prompt_cache.rs), [Map](README.md)
