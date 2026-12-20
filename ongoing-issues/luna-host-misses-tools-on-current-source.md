# The Luna test host finds no tools in the current tool catalog

- **Status** Closed on December 19, 2026 (`luna-rule-live-20261219`).
- **Priority** P1.
- **Confidence** Verified.
- **Found** December 19, 2026, PC source `384d9fb4` (binary `3ac9dacf`), Claude session 29ca9ac3.

## What happens

`catalog()` in `eval-train/luna/cli_host.py` reads the tool names from the harness prompt with a pattern that expects exactly three lines between `## Workspace Tools` and the first tool. Since commit `dba182c`, `render_compact_tool_catalog` (`crates/codebox-rig-adapter/src/cli_driver.rs`) writes a fourth line ("End the reply at </tool_calls> ..."). The pattern no longer matches, `catalog()` returns nothing, and the work order sent to Luna offers no operations. Every Luna test of a build from the current source would run with an empty operation list.

## Evidence

- The stored first request of `luna-cli2.9feElPeC` gives 10 tools. The first request of binary `3ac9dacf` gives 0 with the same function.
- With the pattern changed to skip any number of lines that do not start with `- `, the tool list and the whole work order are identical on all 718 stored requests in `/home/evaluator/runs/reach.Zu3ilBJx/p-req`, and today's request gives the same 10 tools.
- The changed pattern: `r"(?m)^## Workspace Tools\n(?:(?!- )[^\n]*\n)*((?:- [^\n]*\n?)+)"`. A patched copy is at `/home/evaluator/runs/reach.Zu3ilBJx/gen1/code/luna/cli_host.py`. The checkout is not changed.

## What would settle it

Apply the pattern in `eval-train/luna/cli_host.py`, reinstall the matching Mac operator and evaluator controller (the host script's hash is part of the route's identity), and add a test that fails when the catalog holds tools and `catalog()` returns none.

## Fix

December 19, 2026, `rule-proposer-20261219`. `catalog()` uses the pattern above and raises `ValueError("unreadable tool catalog")` when the heading is present and no tool line can be read, so a Luna run fails instead of sending a work order with no operations. Tests: `test_catalog_reads_tools_after_any_number_of_instruction_lines` (three, four, zero and six instruction lines) and `test_catalog_with_a_heading_and_no_readable_tools_fails` in `eval-train/tests/test_luna_cli.py`. Checked on the 718 stored requests: the same tools as before, none raises; today's first request gives 10 tools. Mac and PC checkouts hold the same file.

## Installed verification

[Current bench](../eval-train/guide/luna-production.md). Both sides use host digest `81fe368f`.
The scripted repair saved the change and passed both grades. In the fresh parent record all 79 live
requests contained ten tools, all 48 tasks saved edits and the host rendered each request identically
on audit. Reopen if any catalog is incomplete, the host identity differs or the rendered request drifts.
