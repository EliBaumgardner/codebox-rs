# Ongoing issues

Problems found in the harness that are not fixed yet, one file per issue. How to add, update and close an entry is in [`../AGENT_PROCEDURES.md`](../AGENT_PROCEDURES.md), *Logging an issue*. What the harness is meant to be is the plan ([`../docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md`](../docs/archive/IMPLEMENTATION_PLAN_COMPLETED.md)) and what is built is [`../docs/ARCHITECTURE.md`](../docs/ARCHITECTURE.md); both are local files, as *Documents* in the procedures explains.

| Issue | Priority | Status |
|---|---|---|
| [The decision runtime's remaining connections: owed trees and checks, and four tools](decision-runtime-connections-open.md) | P1 | Open: tree runtime, measurement tools, flow runtime and the eval ledger done; turn floor measured; connected to the agent loop in-process for projects that name a harness flow; the turn tree's owed trees and checks, claims/paths/replay and doctor open |
| [A research answer the answer check sends back is rarely corrected](answer-check-fix-not-carried-through.md) | P1 | Open: the person is now told when an answer goes out unpassed (tested); after the project stated its term, 0 of 3 live answers repeated the claim; an agent that ends silently after a hold is not sent back |
| [A research conversation gives a different list of parts each turn](research-answers-change-between-turns.md) | P1 | Open: the method and the project's flow now give the agent the principle and what stands in for the agy workers (live, one run: turn 2 kept turn 1's parts and named its withdrawn claims); turn 1 is still not built from a full search, and no check holds a silent change, since no decision-model wording held one on the measured cases |
| [TUI hot-reload blocks reattach during an active agent turn](tui-hot-reload-blocks-reattach-mid-turn.md) | P1 | Fixed in the working tree and covered by daemon tests; closes after the live TUI hot-reload check |
| [The harness is hand-written where Rig's harness crates provide it](loop-hand-written-where-rig-provides.md) | P1 | Open: owner's direction is to integrate (2026-12-07); inventory done, the flow's tool gate verified as a plugin on Rig's kernel; nothing moved yet, order of work in the file |
| [Guardrails are chosen by permission mode, not per turn by the policy](guardrails-chosen-by-permission-mode-not-per-turn.md) | P1 | Open, partly fixed: a project's flow can now choose each action's checks (tested); no flow sets them yet, a project with no flow gets one fixed list per permission mode, and the tool tier is not built |
| [The Gemini and Codex command lines are sent the whole conversation at every step](gemini-and-codex-cli-resend-whole-history.md) | P2 | Open: `claude-cli` and `agy-cli` resume; these two declare `ResendsHistory` and the status line shows it |
| [Jev classifier escalates clear edit requests to read-only](classifier-writes-floor-escalates-clear-edits.md) | P2 | Open for projects with no harness flow, needs measurement on labelled prompts |
| [The harness config hard-codes one person's home folder](home-path-hard-coded-in-harness-config.md) | P2 | Open, owner question: the path is in a pushed commit |
| [Removed-definition check counts calls to other classes' methods of the same name](orphaned-caller-matches-bare-names.md) | P2 | Open, settled by the plan: clangd, measured against CodeBox's fixtures |
| [Public items that nothing outside tests uses](public-items-used-only-in-tests.md) | P3 | Open, each item checked against the plan |
| [CLI clippy warnings and formatting drift](build-hygiene-warnings-and-formatting.md) | P3 | Open, owner question |
| [Two eval-train test modules fail to collect outside one setup](eval-train-tests-need-environment.md) | P3 | Open, owner question |
| [The declaration-groups check has not been seen opening a line in a live turn, and no profile switches it on](declaration-groups-not-run-live.md) | P2 | Open: two live turns on 2026-12-09 reached only its unsure note, which the agent acted on; a live turn where the harness opens a line and two measurements owed |
| [The project's full gates have had no live run, and three unit checks are not declared](project-style-checks-not-run-live.md) | P2 | Open: the grouping unit check tells with the edit and holds at the end, run live on 2026-12-09 (code grouped in 6 of 6 turns); the full gates' live run and three more unit checks owed |

Priorities: **P0** wrong output, crashes, unsafe writes; **P1** a mechanism that does not do its job; **P2** wrong or misleading behaviour with a workaround; **P3** polish and hygiene.
