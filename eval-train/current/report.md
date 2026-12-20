# Reproduce the recorded Luna comparison

The staged report is read-only. It does not send a new proposal, continue the four unstarted cases or change the parent. Use the operator SSH destination in `HOST` with the evaluator account available.

```sh
cd "$HOME/.local/share/codebox-luna/acceptance-dhX1geui"
python3 -B drive_rrsi.py "$HOST" objective-report /home/evaluator/runs/luna-bench.3hmWYLTR
```

The staged Mac directory's `controller-path` identifies the isolated evaluator copy. The [relay](../../eval-train/drive_rrsi.py) checks identities before and after the operation. The [archive reader](../../eval-train/objective_report.py) validates the saved inputs and legacy decision, then checks trigger coverage and continuation spend.

Compare the result with the [saved report](../../eval-train/results/2026-12-19-objectives/report.json). The relay wraps it in a progress object and indexing time can vary. A hold containing an evidence error is not a candidate score.

Expected invariants are 48 parent rows, six affected follow-ups, two observed pairs and 214,875 continuation tokens. A disagreement requires an evidence audit before reuse.

[Case interpretation](../../docs/evidence/luna.md), [Accounting](generation-cost.md), [Evaluation index](README.md)
