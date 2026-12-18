# Start here

Where to find each thing a session needs to know about CodeBox. The files in this folder answer the first six questions. The other entries are symlinks to the source documents; links inside a symlinked file are relative to the source path in the last column.

| Question | Open | Source |
|---|---|---|
| Where is the project now? | [state.md](state.md) | this folder |
| How did it get here? | [history.md](history.md) | this folder |
| What are we looking into next? | [future.md](future.md) | this folder |
| What does the latest test data say, and what must a new test beat? | [latest-results.md](latest-results.md) | generated from `eval-train/results/records/` |
| What has the owner had to correct more than once? | [corrections.md](corrections.md) | this folder |
| What does a term mean? | [glossary.md](glossary.md) | this folder |
| How do I work in this repository? | `procedures.md` | [AGENT_PROCEDURES.md](../AGENT_PROCEDURES.md) |
| Which rules govern evaluation now? | `guide/decisions.md` | [eval-train/guide/decisions.md](../eval-train/guide/decisions.md) |
| What does each study guide cover? | `guide/README.md` | [eval-train/guide/README.md](../eval-train/guide/README.md) |
| What is every decision ever made, with its evidence? | `decision-log.json` | [eval-train/evaluation_decisions.json](../eval-train/evaluation_decisions.json) |
| Where are the full write-ups and data? | `results/` | [eval-train/results/](../eval-train/results/) |
| How do I design and run an evaluation? | `playbook.md` | [eval-train/EVALUATION_PLAYBOOK.md](../eval-train/EVALUATION_PLAYBOOK.md) |
| What decision rules apply to a measurement? | `methodology.md` | [docs/EVALUATION_METHODOLOGY.md](../docs/EVALUATION_METHODOLOGY.md) |
| Where does the code fall short of the plan? | `issues/` | [ongoing-issues/](../ongoing-issues/) |

## Commands

- `python3 -B scripts/evaluation-context.py --check`: the latest decision for each topic, and alerts. Run before evaluation or promotion work.
- `python3 scripts/results.py --check`: validates the result records and fails if `latest-results.md` or `state.md` is behind the decision log.
- `python3 scripts/research-coverage.py status <session-id>`: which earlier conversations and documents this session has read.

## Before answering about evaluation or the project's direction

1. Read [state](state.md), [latest results](latest-results.md) and [corrections](corrections.md).
2. Read [future](future.md) and [history](history.md).
3. Read the earlier conversations the coverage command lists as unread, oldest first. State is a summary; the conversations hold the owner's reasons.
4. Check that the newest decision in `decision-log.json` is the one `state.md` names. If not, the state is stale: read the newer entries.

## After a test or decision

1. Add the decision to `eval-train/evaluation_decisions.json` and a record to `eval-train/results/records/` ([format](../eval-train/results/RECORD_SCHEMA.md)).
2. Run `python3 scripts/results.py`.
3. Rewrite [state.md](state.md) for the new decision, add a line to [history.md](history.md), and update [future.md](future.md) if planned work changed.
4. Run `python3 scripts/results.py --check`; it fails until step 3 is done.
