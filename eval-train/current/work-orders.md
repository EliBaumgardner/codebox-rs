# How a Luna work order becomes a tool call

The Mac host generates a structured response. The isolated worker performs authorized operations. Follow the same step ID and workspace version across both ends.

1. [request_state](../../eval-train/paired/delivery.py) derives phase, editable paths and changes from the current files and their original contents. The initial draft and a correction can have different instructions.
2. [active_profile](../../eval-train/luna/cli_host.py) resolves the actual route. Selecting `recheck` can produce a scoped initial draft, brief clean review, qualifying correction review or ordinary control prompt. Record the selected and effective profiles separately.
3. `decode_action` checks the state-aware `text` and `operations` envelope, parses arguments and returns typed tool calls. Literal markup remains data. A well-formed empty first order can trigger a clarification within the same allowance.
4. [The study host](../../eval-train/luna/cli_study.py) and [reach runner](../../eval-train/reach.py) record requests and usage. Check the tool catalog and rendered prompt digest before comparing attempts.

**If no edit lands**, distinguish missing tools, empty operations, invalid arguments, a guard refusal and a write that was later undone. Each requires a different fix.

[CLI tests](../../eval-train/tests/test_luna_cli.py), [Installed bench](luna-production.md), [Grading](grading.md)
