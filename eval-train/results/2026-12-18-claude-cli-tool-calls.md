# claude-cli tool calls: text protocol against the CLI's own tool calls (2026-12-18)

## The defect

The owner's session `~/.local/share/codebox-rig/active/codebox-rig-repl-1797560968.jsonl` (2026-12-18) had three answers no one could act on:

- one agent message that was only `<invoke_placeholder>` tags;
- the "higher purpose" answer given twice;
- an answer about saving the reply to a scratchpad.

## Cause

Until this change, `claude-cli` ran `claude -p --tools "" --max-turns 1`.

- The model was told to write a call as `<tool_calls>[...]</tool_calls>` text, and it received the results as `[TOOL_RESULT]` text.
- Nothing ended the reply at the call: the process had no stop sequence and no native `tool_use`. So the model often went on past its call block. It wrote the results it expected, answered from them, and sometimes fell back to the call markup it was trained on (`<invoke ...>`).
- `parse_optimistic_turn` (`cli_driver.rs`) discarded the text after the calls and noted that the results were invented. The model's next message then sometimes explained or repeated the discarded text, and the person saw it.

This is the hallucinated-observation failure that ReAct agents avoid by stopping generation at "Observation:" ([ReAct stop sequences](https://qubittool.com/blog/react-framework-explained); [ReAct agent study](https://arxiv.org/pdf/2506.15567)). The Messages API avoids it by ending the response with `stop_reason: "tool_use"` ([How tool use works](https://platform.claude.com/docs/en/agents-and-tools/tool-use/how-tool-use-works)).

Prompted tool formats that differ from the model's trained format raise hallucinated calls and results:

- [MCPVerse](https://arxiv.org/pdf/2508.16260) measured more than 70% hallucinated calls for Claude-4-Sonnet given schemas in the prompt.
- See also [ToolBeHonest](https://arxiv.org/abs/2406.20015v1) and [Natural Language Tools](https://arxiv.org/html/2510.14453v1).

## Change

`crates/codebox-rig-adapter/src/claude_native.rs` serves the turn's tools to the CLI from a loopback MCP server, so the model calls them as its own `tool_use` blocks.

- The API ends each message at the calls, and the kernel runs the calls with its guardrails as before.
- One CLI process lasts the whole turn. It waits on each call until the kernel's results come.
- A final answer ends the process, and the next turn resumes its session.

When the kernel changes the tools mid-turn (a talk-only turn starts with `load_tools`), the server serves the new set and sends `notifications/tools/list_changed` on the stream of the first result. `CODEBOX_CLAUDE_TOOLS=text` brings back the text protocol.

## Benchmark

The benchmark is in [`eval-train/benchmarks/claude-cli-tool-calls/`](../benchmarks/claude-cli-tool-calls/) and the raw results are in its `results/`.

- Model: `sonnet`, claude 2.1.352, on the Mac.
- `claude-wrap` records every CLI process.
- Two builds of the same source were compared: one with the text protocol (`baseline`) and one with this change (`native`).
- Cost uses Sonnet list prices: input $3/M, cache write $6/M, cache read $0.30/M, output $15/M.

| Set | Build | Correct | Runs with invented results | Text after calls | Prompt tokens per run | Output per run | Cost per run | Seconds |
|---|---|---|---|---|---|---|---|---|
| Fixture, 5 tasks x 4 (`run.py`) | baseline | 20/20 | 5 | 7 | 6,688 | 764 | $0.0293 | 7.7 |
| | native | 20/20 | 0 | 0 | 6,781 | 173 | $0.0134 | 4.7 |
| Fixture, 5-turn session x 3 (`run_mt.py`) | baseline | 15/15 | 0 | 2 | 43,512 | 2,236 | $0.0747 | 43 |
| | native | 15/15 | 0 | 0 | 37,456 | 533 | $0.0358 | 24 |
| SequenceTree, 3 questions x 2 (`run_any.py`) | baseline | 5/6 | 1 | 1 | 234,480 | 2,746 | $0.4043 | 30 |
| | native | 6/6 | 0 | 0 | 191,914 | 827 | $0.2507 | 24 |

- **Baseline failures.**
  - In one fixture run (`locate-0`), the model wrote `<invoke name="verify_claims">` markup repeatedly, used 5,864 output tokens, and needed a repair call.
  - The failed SequenceTree run (`safepoint-0`) gave the person only the harness's notices ("Your reply was empty"), which is the incomprehensible-answer class.
- **Prompt tokens.** The native first message carries about 640 more prompt tokens (the API's tool-use instructions and the schemas), and most of them are read from cache. Over a session the native build sends fewer, because each step no longer starts a process that rereads the conversation.
- **Answers.** Wording and length are the same; the side-by-side check is in the `answer` files. In the 5-turn session the native build resumed the session on every turn after the first, and turn 4 ("What was the first question I asked you about the code?") was answered from the earlier turns.
- **Which build each set used.** The single-turn set ran on the native build from before the `load_tools` handling. The handling changes nothing for these tasks, which offer the full tool set from the first step. The session and SequenceTree sets ran on the final build.

## Checked by hand

- A whole-history restart, where earlier calls are rendered as text, still gets native calls: 6 of 6 runs, with no text-protocol markup in the answer. The prompt and the stand-in server are in the benchmark's `restart-check/`.
- Talk-only turns ("hello") answer without calls, on the Mac client and on the PC (`~/src/codebox-rs/target/release/codebox-rig`).

## What would change the decision

Reopen if any of these is seen:

- a CLI version that no longer refreshes tools after `notifications/tools/list_changed`;
- one that runs MCP calls outside `--allowedTools mcp__codebox`;
- native runs that lose resume across turns;
- a measured task set where native answers are less often right than text-protocol answers.
