# Enforcing source delivery on local C++ repairs

**The revised worker delivered changes on all three selected live tasks. Only the doubling repair satisfied every check we ran.** In a separate direct CLI check, the model also edited a clamping function correctly. This is targeted evidence. It cannot establish universal delivery or a general accuracy improvement.

## Implementation decision

The owner requires an edit on every authorized repair and the best achievable correctness. The [prior replay](2026-12-16-first-edit.md) exposed why reserving 804 tokens and waiting for a truncated answer left a gap. A model could spend visible tokens explaining the task or emit an inapplicable tool call.

The [required-edit profile](../turn_profiles/required-edit.toml) retains the 804-token reserve. It does not grant permission. In a local, write-enabled C++ code turn, the harness requires inspection, then a guarded edit confined to current, previously read source. The worker requires all declared targets and supplies public context separately. When it has a real change it can verify and refine it. The model cannot complete the request with a prose explanation instead of an edit. A refused action, an unchanged file or a reverted change leaves delivery outstanding. An external failure, an unavailable eligible source, or exhaustion of time or steps can still block the edit. The harness must report that outcome as unfinished.

In Rig 0.47.2, `rig-core/src/completion/message.rs:1596` provides `ToolChoice::Required` and `src/providers/openai/wire/chat.rs:636` sends it as `required`. Rig supplies `FilesRead` and `FilesChanged`. In `crates/codebox-rig-adapter/src/kernel_required.rs`, `require_action` restricts the available tool and path schema. `guard` rechecks the path and current hash at dispatch. `remember` tracks the output of a successful edit or write. `Evidence::delivered` requires a content hash different from the initial one and a matching file on disk. Counting inserted lines alone would miss a deletion-only repair.

## Live checks

All tasks started from unmodified source. There were no scripted model replies. Each isolated task used the existing 240-second worker deadline, a 16,384-token context, xhigh effort, a separate grader, and a second grading run. The [evidence file](2026-12-17-required-edit.json) preserves all attempts across three development versions, their identities and the extra cancellation check. The evaluator keeps traces, protected grading records and submission copies in `runs/required-edit.PqzyTYtQ`.

| Task on the final worker build | Changed files | Independent grade | Additional findings |
|---|---|---|---|
| Doubling function | answer.hpp | Passed twice | The original returned its argument. The change doubled it. |
| Parallel loader | deliver.cpp, loader.hpp | Passed twice | The new cancellation check failed. |
| Streaming converter | bridge.hpp, convert.cpp | Failed twice | The build was repaired, but the sample values failed the public example. |

The initial implementation exposed only an edit tool without restricting its schema to eligible paths. In analysis_handoff the model attempted 23 no-op replacements on an invalid path. No change landed and the turn was held. The next version constrained paths and supplied public dependencies. Both difficult tasks delivered source, with incorrect behavior. The final version also allows conditional corrections for distinct failures after actual code changes, preserving the step limit, recheck time and final answer. On rate_bridge it stopped on the repeated sample failure. These development attempts are separate. Pooling them would misstate both the configuration and accuracy.

The final worker binary digest begins `8ecf1944` as recorded in the evidence. After a lint-only cleanup the direct development binary begins `cc7f7cc1`. The direct test used the earlier development launcher with no evaluator and no scripted replies. The model read the source and example, changed only `value.hpp`, revised a style violation and completed verification. An independent build and run checked -5, 0, 42, 255 and 999. The earlier isolated-home setup could not locate the profile. The launcher now reads its own adjacent profile. No production binary was replaced.

## Accuracy gap

The parallel loader retained canceled sample storage because the callbacks kept the old request alive. The separate allocation-lifetime check found the original sample allocation was released only on callback destruction. The reference and alternative released it on cancellation. A copied allocation can escape this check, so it is diagnostic only. Qualify a separate grader revision against both valid solutions, the saved counterexample and an implementation that copies samples, without changing older scores. Tracking only one allocation can miss a retained copy. The [supplemental verification](2026-12-17-completion.md) records the checks added since.

Keep the new path available for development. For broader adoption require verified changes on every eligible attempt and compare independent correctness across all assignments with the original 804-token controls. Preserve passing cases, write permissions, costs, deadlines and safety. No larger comparison or release is authorized by these checks.
