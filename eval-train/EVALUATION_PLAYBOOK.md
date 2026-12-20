# Running an evaluation

Use the [method](../docs/EVALUATION_METHODOLOGY.md) to choose a test. Use the [operator index](current/README.md) for commands and evidence requirements. This checklist does not authorize inference.

## Before forming a hypothesis

1. Run `python3 -B scripts/evaluation-context.py --check` from the repository root. Read the current sources. Recheck the actual route, version and account boundaries. Resolve alerts.
2. Inspect the user request, affected code, failing artifact, receipts and an appropriate successful control. Identify the first divergence and plausible alternatives such as ordinary retry variance, unmet prerequisites or a grading defect.
3. Check the governing decision and its scope. For new work, investigate relevant original research, current implementations and contrary evidence. Explain which observation would change the decision. Reuse valid matching evidence.

## Design study

- Freeze the objective, unit of analysis, controls, error budget, useful effect, safety margins, costs and stopping criteria. Predeclare all candidates and analysis points. Separate diagnostic cases from a representative comparison.
- Pin independent grading and test it with a failing starter, alternate correct repairs, plausible shortcuts and a protected success. Hold on inconsistent grades. Never let candidate code control grading or access private evidence.
- Price all phases before dispatch. Assess no-change controls, broad and local improvements, concentrated and cumulative harm, delayed or missing observations and cost overruns. A simulator may use latent effects to evaluate decisions. Its scorer sees only deployment observations.
- Freeze the design before fresh validation seeds. Keep development and qualification samples disjoint. A revised design requires its own record.

## Execution and recovery

Reserve a fresh output directory and record all identities. Verify the worker can read, edit, run checks and return a native handoff. Stop on repeated missing edits, invalid work orders, unrelated request changes or unknown charges. Preserve the original evidence. Never issue a duplicate call to fill an interrupted reservation. Recover only from independently reconciled receipts.

Use `python3 -B run_eval.py rrsi --help` from this directory for the controller operations. CLI success alone does not establish a passing verdict. Read the decision, holds, coverage and charge ledger. Follow [the record procedure](../project/README.md#updating-the-record).
