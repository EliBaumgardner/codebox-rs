# Recovering the current evaluator

Run `python3 -B scripts/evaluation-context.py --check` at the active PC repository root. The default view covers all decisions, newest entry first. Read the topic summaries, alerts, relevant sessions, original results and current implementation before deciding. Use `--detail` for sources and reopening conditions or `--json` for the full records. An explicit ID selects a historical lineage and cannot pass the current check.

Append decisions in order. On a new entry set `updates` to a mapping from each affected topic to the decision ID for that topic. Include the decision, evidence, scope, rationale, reopening conditions and relevant session. Use `extends` for ancestry and `supersedes` with `supersession_scope` for replacements. New topics do not erase parallel work.

A dated measurement names its result file, SHA-256 and the specific rates to display. Changed controller or scoring fingerprints hide those rates. Unclassified decisions, unregistered result JSON files, broken links between decisions and evidence drift require review. Verify deployments separately. Unrecorded conversations and changes to external services cannot be inferred from this index.
