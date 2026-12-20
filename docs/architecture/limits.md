# What limits a local request?

[RequestLimits::configured](../../crates/codebox-rig-adapter/src/kernel_run.rs) applies to provider `openai` and model `coder`. It needs a positive `CODEBOX_CONTEXT_WINDOW`. Follow the branch actually selected.

- **Reply reserve.** A positive `CODEBOX_REPLY_RESERVE` below the window reserves space while fitting. The controller determines the actual reply allowance after counting the prompt. An invalid reserve at or above the window disables this configuration.
- **Explicit output cap.** Without that reserve, `CODEBOX_MAX_OUTPUT_TOKENS` sets the cap. A supplied episode limit is reduced by previous spend.

With a configured finish time, `timed_output` caps output at 35 tokens per remaining second, bounded by the configured output. This is a planning rate. The worker timer is authoritative. The evaluation clock lets replay preserve the original timing view.

Shell limits are separate. `bound_worker_shell` constrains the command timeout and output size. An empty timed-out command can return an explicit diagnostic. Check the worker status before interpreting it as a C++ assertion failure.

[Edit reserve tests](../../crates/codebox-rig-adapter/tests/edit_reserve.rs), [Recovery](recovery.md), [Map](README.md)
