# Updating evidence without reintroducing old conclusions

When a measurement changes the operating decision, update the evidence and the interpretation together.

1. Preserve the raw result. Record the decision ID, affected topics, scope, evidence and any explicit supersession. Use the [record schema](../../eval-train/results/RECORD_SCHEMA.md).
2. Review [current.json](../../project/current.json). Each topic ID should still own that decision. Keep one short result entry per applicable question, with a scope, limit and source. Link a focused explanation for the calculation.
3. Regenerate the results and run the [publication checks](../../project/README.md#updating-the-record). The default view filters the full log after validation. Hidden topics can still raise an alert.
4. When moving a guide, keep one canonical page. Use a relative symlink for another entry point. Resolve its internal links from both locations. Run `python3 -m pytest -q scripts/tests` before committing.

A documentation correction alone needs no new measurement. Keep versioned protocol inputs unchanged. For a missing report, use the [checkpoint instructions](../../project/history.md), then verify the record's scope before using any figure.

[Operations](../../docs/operations/README.md), [Instruction loading](../../docs/architecture/instructions.md)
