# From a prompt to a kernel result

[KernelRun::with_models and add_harness](../../crates/codebox-rig-adapter/src/kernel_run.rs) bring together the chosen model, base policy, optional project flow and response check. A configuration error can stop setup before the first provider request.

## One pass through the loop

1. **Prepare.** The policy contributes the system prompt. The session filters the tool list. On a turn call, a situation message is applied before request fitting. Optional read references run after fitting. Compare the outgoing request with the conversation stored on the agent.
2. **Gate.** A pending effect can be refused, answered or held while the project flow or a preview check runs. A refusal becomes a tool result. It is not proof of a disk write.
3. **Execute and review.** Tools publish facts. The harness tracks changed lines, appends post-edit feedback and orders the header report after it. The next model call sees the resulting observation.
4. **Settle.** Ending checks can request another pass. The recorder observes steps, including calls omitted from conversation history. A headless run returns the answer, conversation and touched lines.

## Change review

`add_harness` registers the situation system even for an empty rule map. Conditional registration can change the order of unrelated feedback and invalidate a comparison. Check both an inactive control and a triggered request. Use [kernel_run tests](../../crates/codebox-rig-adapter/tests/kernel_run.rs) for the composed path.

[Flow holds](flows.md), [Context](context.md), [Trace interpretation](traces.md), [Map](README.md)
