# CodeBox current context

Read the sections that match the task. The active checkout is on the PC. Verify the working tree and installed versions separately.

| Question | Current source |
|---|---|
| What runs and what remains unresolved? | [State](state.md) |
| How does the harness work? | [System architecture](architecture.md) |
| How do we evaluate a change? | [Methodology](methodology.md) |
| Which decisions govern the comparison? | [Evaluation rules](../eval-train/current/decisions.md) |
| What do the measurements establish? | [Current results](latest-results.md) |

These five documents and this page form the default reading list. Open a topic below as needed. These shortcuts are relative symlinks to the maintained guides.

| Browse here | Follow a specific question |
|---|---|
| [Architecture](architecture/README.md) | [Why did the turn stop?](architecture/handoff.md) |
| [Operations](operations/README.md) | [Which installation ran?](operations/identity.md) |
| [Evaluation](evaluation/README.md) | [What changed at the first affected request?](evaluation/reach.md) |
| [Evidence](evidence/README.md) | [What do the detection rates measure?](evidence/precision.md) |
| [Open issues](issues.md) | [Which controls reproduce the problem?](operations/verify.md) |

See [engineering procedures](../AGENT_PROCEDURES.md) for implementation work and [the log](history.md) for a named historical question.

## Updating the record

1. Append an evaluation decision with evidence, scope, affected topics, session, reopening conditions and explicit supersession where applicable to `eval-train/evaluation_decisions.json`. Add the [result record](../eval-train/results/RECORD_SCHEMA.md).
2. Review [current.json](current.json). Set its decision ID to the new head, update the affected topics and select only the measurements that remain applicable. Replace superseded summaries. Keep raw evidence in the result store.
3. Rewrite [state.md](state.md) to identify the new decision in its opening paragraph. Update the relevant method or operator page and add one line to the log if the operating decision changed.
4. Run `python3 scripts/results.py`, `python3 scripts/results.py --check` and `python3 -B scripts/evaluation-context.py --check`. Mirror the current files to the Mac. A documentation cleanup alone does not change a measured result.
