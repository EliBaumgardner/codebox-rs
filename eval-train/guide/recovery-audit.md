# Audit the December 18 correction attempts

The [findings](../results/2026-12-18-recovery.md) are for exposed development states only. All provider runs are closed. Do not start a new model request, reuse a reserved slot or promote a candidate with these records. Check the current decision log before planning further work.

To reconcile an existing result without inference, use the frozen source on the evaluator and a new output file. The audit rereads provider usage and runs the registered C++ checks under the existing isolated image. The historical inputs are required. The results directory in the checkout contains only aggregate receipts.

```sh
R=/home/evaluator/runs/review-recovery.1nd2AMDD
A=/home/evaluator/runs/luna-paired.bNyMYdB6/study
LOCK=cd3a312fa31338e4401d3134152b2332e0a223d82a0ebd092c19ccbf8d728f3b
cd "$R/audit"
PYTHONPATH="$R/src" python3 -B review_audit.py "$A" "$R" "$LOCK" "$NEW_AUDIT_FILE"
```

The first two replayed replies in the later diagnostics, or the first in the initial comparison, use fixed worker fixtures. Their placeholder input and output units do not enter fresh provider totals. The exact prompt sent after each advisory is stored beside its provider receipt. The worker request before inserting a notice stays separate. The two hashes must be audited against their respective records.

`review_recovery.py` freezes the paired states. `recovery_receipts.py` reconciles receipts and rejects repeated slots, missing charges and unverified stops. `recovery_checks.py` preserves additional observations separately. `retained_review.py`, `public_witness.py` and `memory_diagnostic.py` are scoped diagnostics. The saved paired runner, memory runner and feedback helper in `results/review-recovery/frozen/` identify exactly what ran. The new paired runner checks a proven local refusal before calling the completion grader. Other interruptions still block progress. The new memory version also reports a previously seen sequence of failures even if file hashes differ.

The supplementary examples must be operator-owned and bound to the public starter. Never use evaluator-only assertions in the prompt. A repeated failure should result in a hold or a genuinely different repair, never a relaxation of the contract. An improvement must retain both contemporaneous and previously passing behaviors.
