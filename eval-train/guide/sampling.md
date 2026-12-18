# Choosing problems for a harness change

Use a targeted development sample to find out **why** a change works. Keep a separate sample of ordinary work to measure **how often** it helps.

1. Name the behavior before picking tasks. For navigation, use historical repairs where the request omits the file path and the fix depends on finding a caller and its implementation. A directory listing alone says little about whether navigation mattered.
2. Group related fixes before splitting. Reserve untouched families for validation and confirmation. Check the starter, reference, alternative repairs and plausible mistakes using the [playbook](../../eval-train/EVALUATION_PLAYBOOK.md#build-the-panel-and-challenge-the-grader).
3. Run the unchanged target setup in randomized pairs. Record wrong code, missing submissions and invalid trials separately. Inspect where each failure occurred. Keep stable successes for regression checks and stable development anchors.
4. Repeat on a later block without consulting candidate scores. Check whether the same difficulties persist. Keep screening scores separate from the eventual comparison.
5. [Review the decision](decisions.md) before spending on a candidate. If too few independent families remain, reconsider the source of the tasks. Freeze the new comparison before scoring.

## Admit a repair before seeing scores

Record the request, callers, state owner, invariant, allowed changes, competing designs and smallest schedule that separates a convincing partial fix from a complete one. Show where a tool, build diagnostic or feedback could change the result. Keep the contract visible and hide only the check inputs. Label reconstructed requests. Reject cosmetic bugs, trivial deletions, disguised duplicates and solutions present in comments, tests or history.

Require the starter to fail, a plausible partial fix to pass the example and fail hidden checks, and both a reference and an independent alternative to pass all checks including prior behavior. Check that tests ran. A skipped required check invalidates evidence. See the [coding evaluation audit](https://openai.com/index/separating-signal-from-noise-coding-evaluations/) and [reported environment skip](https://github.com/SWE-bench/SWE-bench/issues/684).

Group by underlying decision. Reserve disjoint validation and confirmation families first. Draw within [workload cells](luna-work.md) by recorded seed. If too few qualify, document the shortfall. Keep every selected outcome. For a ceiling remove more decision logic. For a floor restore scaffolding. For delivery faults fix the route. Test the revised recipe on fresh families.

[Evaluation guide](README.md)
