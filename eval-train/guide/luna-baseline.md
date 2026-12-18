# Luna Low baseline for C++ repairs

The [first CLI run](luna-cli-results.md) stopped early on December 16. The owner clarified that the control is plain Codex CLI with no CodeBox layer. The [local diagnostics](component-results.md) stopped. Keep them separate.

## Scope after the research review

The proposed 432 assignments estimate repeatability on a fixed panel. No changed harness enters this study. The old [design study](../results/2026-12-15-design-study.md) measured a different experiment with a candidate and a protected task. Its power figures cannot validate this budget. Treat the counts, mix and runtime ceiling as planning choices. Lock them before scoring.

## One frozen study

Select [48 fresh families](luna-work.md), one single-request repair each. Run three time blocks. In every block give each task three fresh sessions in balanced randomized order.

- A and A2 each use the same unchanged CodeBox binary, routing, tools and worker. Their difference measures repeatability.
- B opens an ephemeral plain Codex CLI session with the same requested Luna Low settings. It can edit and check its workspace. A and A2 use the same CLI through the CodeBox worker. Repeat independently across blocks. Compare the average of A and A2 with B within each family. Report A versus B and A2 versus B separately as checks. They share B. The two setups differ in tool access, turn structure and feedback. This contrast estimates total workflow value.

This yields 144 matched triples, 432 assignments, 48 families. Three B draws per task would estimate plain CLI variation on fixed inputs. Six CodeBox draws measure the whole system. Subtracting their variances cannot isolate a harness effect. These are independent first attempts, never retries.

Use the same request, complete small source tree, visible example, editable scope and solver deadline. Use the actual on-disk edits of each workflow. Record CLI usage on each completed turn, including any overrun of the API budget reference. Test the writer with round trips. No inferred edits or fragment recovery. Grade the same final tree contract twice in clean isolation. Only public feedback is available during CodeBox work.

Read [execution limits](luna-execution.md) and [how to interpret results](luna-variation.md) before scheduling. Publish this development study before choosing a change. Later, compare a changed CodeBox with a contemporaneous unchanged build under matched tools, feedback opportunities and budgets except for the intended change. Reserve separate families for validation and private confirmation before development begins.
