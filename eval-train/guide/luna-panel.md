# Luna C++ development panel

This record describes the original cases. The [continuous workflow](luna-workflow.md) replaces the twelve exposed cases. Use `--original` to reproduce only the historic task packs. Native qualification of either exact set is described below.

On December 16, 2026, all 48 families passed native qualification on the development PC. That result checks the fixtures. It establishes neither model performance nor readiness for scored work. Use the [implementation plan](luna-implementation.md) and [execution limits](luna-execution.md) for the separate isolated qualification and delivery checks.

## What the tasks measure

These are new C++20 reconstructions of decisions in three projects. The prompts, interfaces, inputs and control implementations were written for this panel. Each [case file](../luna_cases/) names the project, revision, source file and relevant behavior. Those references ground the problem. Small simulation rules such as the hop size, metering limits and exact event representations belong to the fixture. They can differ from the original product. Generation requires no access to private repositories.

The [six areas](luna-work.md) each have two integration tasks, four tasks about an invariant and two design tasks. An integration request connects existing behavior to another path, an invariant request needs a decision across states or boundaries, and a design request coordinates multiple responsibilities. These labels describe the work intended. Model difficulty is unmeasured. Nine tasks have two editable files and 39 have one. Several single-file tasks also link independent clients.

This is a purposive sample. We picked the eight cases per area before any scored results. There was no larger qualified pool from which to draw randomly. The assignment seed randomizes presentation. It cannot make the workload representative. SequenceTree supplies 34 cases, Kit-Cat eight and ArsNovaUI six. Shared designs, dependencies and authorship can correlate results. Restrict inference to the [fixed development panel](luna-variation.md). Every task is `evolve`. No validation, confirmation or retention set is supplied here.

## Family review

Read each file's `@prompt`, `@common`, `@start`, `@review`, `@fix`, `@alt` and `@bad` with its public `@example` and private `@check`. The review identifies the state owner, two implementation approaches and the incomplete repair or differentiating schedule. The programs show the callers and exact assumptions. The alternative is a separately implemented answer within the same study. It has no claim to independent authorship.

The review compared underlying decisions, including between areas and against the [earlier component studies](fresh-repairs.md). These distinctions guided inclusion.

- Audio separates routing and fade geometry from stream phase, host sync, script accounting and removal of orphaned voices. Timing a release independently of the next step in [duration_track](../luna_cases/duration_track.case) differs from preserving admission order and overflow warnings in [flag_queue](../luna_cases/flag_queue.case). Neither exercises the earlier note-holder or voice-stealing repair.
- Communication separates FIFO order in [event_fifo](../luna_cases/event_fifo.case) from overwriting an unread value in [puck_mailbox](../luna_cases/puck_mailbox.case), atomic counter consumption, sender wakeups, publication after quiet time and console batching. A save during an edit reads the last committed document plus a live parameter. [graph_delta](../luna_cases/graph_delta.case) instead requires reuse of unchanged node identities across transactions. Neither measures when retired audio objects can be reclaimed.
- Plugin state separates importing presets, host notification, window lifetime, structural screening, schema migration and recent-file order. [save_switch](../luna_cases/save_switch.case) tests the order of saving and opening when paths alias. [workspace_scan](../luna_cases/workspace_scan.case) distinguishes missing directories from deletion and blocked I/O.
- UI separates key hit order, menu placement, overlay capture, span grouping, selection preview, elapsed-time animation, graph movement and callback lifetime. The shared [frame_clock](../luna_cases/frame_clock.case) is counted once regardless of how many downstream plugins use it.
- API tasks distinguish binding defaults, weighted choice, pitch anchors, chain repair, folder ordering and speculative traversal. [mapping_history](../luna_cases/mapping_history.case) tests history boundaries and session interchange. [paste_links](../luna_cases/paste_links.case) tests remapping copied parents, independent of geometric movement.
- Build cases separate resource lookup, per-target definitions, call redirection, wire compatibility, transitive layer constraints, shared linkage, option propagation and opaque ownership. [build_slice](../luna_cases/build_slice.case) resolves ordered definition overrides. [layer_edges](../luna_cases/layer_edges.case) detects forbidden dependencies from multiple roots. Both use graphs with different correctness criteria.

A concrete correction during review mattered for [frame_clock](../luna_cases/frame_clock.case). Copying a callback into a frame could pass the removal trace while discarding a mutable functor's state. The reference now keeps the callable alive separately from its lease. A two-frame test counts calls inside the functor and checks immediate detach on self-release. Reopen a family if an accepted repair violates the visible contract, a sound alternative is rejected, or another case turns out to exercise the same fix. Preserve the original evidence and issue a new panel before measuring a revision.

## Generate and reproduce

From `eval-train` on the PC, with the evaluator environment active and a new destination for each run, use the following commands.

```sh
base=$(mktemp -d)
python3 build_luna_panel.py "$base/panel"
python3 check_luna_panel.py "$base/panel" "$base/native" --jobs 5
python3 -m pytest -q tests/test_luna_panel.py
```

The [builder](../build_luna_panel.py) writes relative paths into `tasks.json`. The task's `task.json` contains the request, locked files, compiler and grading command. Give a solver only the request and `workspace/`. That directory includes the failing example, headers, necessary client code and `sh check.sh`. A failed public assertion reports the expression and source location so a tool-using workflow can revise. Public success alone leaves the hidden requirements unresolved. Keep the task's `solution/` and `hidden/`, the entire `controls/` directory, source case files, guide and evidence outside all solver workspaces. Controllers can read the origin and review at `controls/<id>/review.json`.

The [native checker](../check_luna_panel.py) rebuilds trusted cases in temporary storage and compares every file hash before grading its own copies. It invokes [workers.grade](../eval_suite/workers.py) on fresh trees. Never use native execution for submissions. Build cases use `clang++`, all others use `g++`, with C++20 and pthread support. The public example and hidden tests each compile a separate executable and emit a completion line after the checks. The shell verifies each line. The checker requires evidence of an actual failed assertion for the two negative controls. A compilation error does not qualify either one.

The December 16 native run used GCC 15.2.0 and Clang 21.1.8. Across 192 grades, 48 starters failed a public assertion, 48 incomplete repairs passed publicly and failed a hidden assertion, and 96 reference or alternative repairs passed both programs. Each case has four logs and a result in its evidence directory. The top-level `files.json` records input hashes and `results.json` records compiler versions and outcomes. The [panel tests](../tests/test_luna_panel.py) check reproducibility, grading scope, malformed cases, tampering and evidence handling. Eight tests passed.

- The panel fingerprint from `campaign.fingerprint(workers.files(panel))` was `d4a72be71caee4dd2f8e624a048a35b170db1c6d400c34203dd2474b16025dbd`.
- The SHA-256 digest of native `results.json` was `1c3ab5aa408782824a3b28ecd482760d842c92b6aba9f9b7601d5452b25f7307`.

## Limits of the checks

Passing means the observed compiled behavior met these examples. It does not prove API compatibility for every caller, absence of races or full correctness. There is no source-style score. Individual workflow gates can still influence what edits reach grading. The UI, DAW, message loop, graph, disk and script engine are reduced interfaces. The build cases compile genuine C++ translation units and simulate selected project or dependency rules. They omit the original application build, SDKs and deployment.

Concurrency cases combine serialized schedules with real threads on selected paths. They allow synchronization that could be unsuitable for an audio callback. The allocation probes in `event_fifo`, `flag_queue`, `live_shape` and `onset_delay` cover ordinary C++ allocation on exercised paths. They cannot rule out direct allocator calls, aligned allocation, blocking or missed deadlines. Qualification does not measure deadline reliability, repository discovery or long-running maintenance. The [sampling rules](sampling.md) require fresh independent work before any production decision.
