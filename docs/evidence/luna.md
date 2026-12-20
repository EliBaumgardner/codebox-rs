# Why the failed-check rule stopped

The [saved Luna comparison](../../eval-train/results/2026-12-19-rrsi-luna/evidence.json) began with 48 parent repairs. All saved edits. Thirty-four were verified deliveries.

- **Eligible.** Six first public checks failed and had follow-ups. Three were compiler errors and three were assertions. The other 42 requests matched the parent.
- **Active.** All six eligible follow-ups received the instruction. The two continued candidates made additional edits and checks.
- **Resolved.** Neither assertion passed. Neither unchanged retry delivered a repair. One retry reached the call limit. [The audit](../../eval-train/results/2026-12-19-rrsi-luna/limit-audit.json) recovered a failing artifact and preserved its missing handoff.

With four opportunities left, even four wins and no losses give a one-sided tail of 1/16, above 0.05. Stopping settled the recorded decision. It left compiler behavior unknown.

The [selector comparison](../../eval-train/results/2026-12-19-objectives/report.json) found six applicable cases by event matching, two by stratified sampling and none by prompt BM25 at depth six. One rule on an exposed panel cannot establish a general ranking advantage.

[Repair walkthrough](repair.md), [Evidence index](README.md)
