# Testing the installed CodeBox release with Luna Low

## Current bench installation, December 19

The Mac operator at `~/.local/share/codebox-luna/production` resolves to `1f5c388dc4187ed0`.
Its `controller-path` points to `/home/evaluator/runs/luna-bench.3hmWYLTR/controller`.
The Mac manifest matches this controller. The recheck profile and header policy remain in force.
The rollback pair is `61c00a1bc42e1cd4` and its original controller, both retained.

The installed and staged signed-reference plans and offline evaluator outputs matched byte for byte.
The verified reference is still sequence 1. The desktop launcher is unmanaged (`ad75a900`),
so the signed-release driver must still refuse a desktop comparison. Keep the release checks intact.
The [Luna generation](../results/2026-12-19-rrsi-luna.md) used the installed operator's
isolated development worker and the separately identified current source build.
Use [the current record](reach.md#current-luna-record-december-19) for compatible situation rules.

## Production repair default at the December 17 installation

The owner approved the `recheck` profile on December 17. Run the Mac operator from `~/.local/share/codebox-luna/production` with the matching evaluator at `/home/evaluator/runs/luna-production-winner.4trtnJja/controller`. The signed executable stays at sequence 1. Clear any explicit repair profile override to use this default. For one invocation with the prior behavior, prefix the Mac command with `CODEBOX_LUNA_REPAIR_PROFILE=control`. This also restores the earlier guard configuration. Never export a repair profile for unrelated work.

The production operator now resolves to 61c00a1bc42e1cd4. Its controller-path file pins the evaluator for the offline winner-study command. For Luna checks, supply that same path as the first positional argument. The earlier operator d166f01a051b34ec and controller /home/evaluator/runs/luna-production-recheck.464dKoQ8/controller are the rollback pair. The [published source](https://github.com/EliBaumgardner/codebox-rs/commit/ee36b48721728d94dd3f04fd801a7a831779cbbb) uses generic SSH aliases. Staged and installed checks produced identical signed-binary repair plans and 12,000 identical simulated outcomes without dispatch. The [comparison protocol](winner-study.md) has no authority to promote a candidate.

The production driver records the profile in the plan and passes the same selection to the host. The worker enables the header linkage safeguard. The scoped first call omits local skills and environment metadata. An initial clean review uses the brief reviewer. After a single-file correction with matching edit and public check receipts, the shorter reviewer retains the full history. Headers also require syntax and linkage success. Other follow-ups retain ordinary instructions. A passing example cannot certify the whole contract.

The previous comparison covered three existing repairs twice. It retained all six deliveries and saved 14.05% of total tokens. Worst time increased by 0.520 seconds. On two completed fresh tasks the standard-rate estimate rose 4.45%. The third task was interrupted. The shorter reviewer missed two altered requirements. Keep independent grading, the verified delivery check, budget limits and private qualification separate. The rollout check used `host_abi` in `/home/evaluator/runs/luna-production-recheck.464dKoQ8/canary`. It verifies integration only.

## Verified delivery

For the [December 17 completion audit](../results/2026-12-17-completion.md) use the matching updated operator and controller at /home/evaluator/runs/luna-completion.uL2w25Fc/controller to reproduce that study. For new checks use the production default above. Pin matching source files and host bytes. The installed executable, model, adapter selection and first-edit retry are unchanged.

A new summary records the original grade and a separate completion object. Require verified_delivery for a successful handoff. A pass with an incomplete answer or a failed or inconclusive loader check is held by the updated operator. Inspect review_answer using the original final text and the saved evidence. This flag alone says nothing about whether the answer is true. No hidden feedback goes to the model. For the loader, extra isolated grading after the original check costs time. Include that overhead separately in future timings. Keep the earlier profile measurements separate.

## Historical delivery setup

December 17, 2026. Owner decision `luna-production-adapter-20261217`. **For Luna repair tests, use the installed production harness with the state-aware Luna adapter.** Keep the regular local model, launcher, release pointer, cost holds and search gates unchanged. A test of a different binary must identify it separately.

[Live delivery result](../results/2026-12-17-luna-production.md) and [earlier adapter comparison](paired-result.md). This decision changes the test setup. It does not claim that a model behavior change has cleared [production promotion](promotion.md).

## Exact release identity

From a matching Mac copy of `eval-train`, [the operator](../drive_luna_production.py) checks the live PC release against the managed production pointer and requires no pending recovery. [The evaluator](../luna/production.py) resolves the matching stored object, verifies its bytes, signed decision and release sequence, and runs it in the isolated worker. Reading an old signature establishes provenance of a previously installed release. It cannot authorize a new install. The Mac checks the installation again before and after live dispatch.

Use the evaluator controller at `/home/evaluator/runs/luna-delivery.7SsXIyp4/current` with the matching December 17 Mac copy. A later controller change needs a fresh snapshot. The earlier qualified development study directory is `/home/evaluator/runs/luna-paired.bNyMYdB6/study`. The output must be a fresh absolute evaluator directory. Keep private work separate.

```sh
python3 drive_luna_production.py CONTROLLER QUALIFIED_STUDY OUTPUT
python3 drive_luna_production.py CONTROLLER QUALIFIED_STUDY frame_clock OUTPUT_FOR_ONE_TASK
```

The first command pins the production executable and recreates the 48-family plan with no calls. It rechecks canonical membership, the prior controls and panel digest. It copies no results or prior qualification into the new plan. The second command makes a live, unscored delivery check on one exposed development task, allowing six CLI calls, 240 seconds and a 200,000-token limit checked between calls. A started call may overshoot. A missing or excessive charge holds the verdict. Never rerun a reserved output. To replay a completed check without dispatch use `python3 -m luna.production audit OUTPUT_FOR_ONE_TASK PLAN_DIGEST` in the matching evaluator copy.

## How new tests behave

- `luna/cli_study.py` uses the existing [paired delivery prompt](../paired/delivery.py) for new CodeBox CLI studies, including copies A and A2. It sends the initial or follow-up state, editable paths and actual differences from starting files. A valid empty first action can trigger one clarification within the assignment's call, time and token limits. No new assignment is created. A blocked, malformed or text-only reply is never a successful repair by itself.
- `luna/cli_host.py` binds the Mac host and prompt module together. The read-only model drafts typed operations. Only the separate worker can execute them. Narrative content remains inside a typed envelope even when no actions exist. Embedded markup cannot become a tool call. The historical plain CLI and paired old controls retain their roles.
- `luna/report.py` and `rrsi/transport.py` audit the request state, prompt, response and usage against saved evidence. Use the original frozen evaluator for historical replay. A new controller, host fingerprint and delivery policy invalidate old root receipts. Do not mix historical and current trials.
- The [recursive transport](rrsi.md) also uses state-aware delivery in newly resolved plans. Its independent development binary still requires duplicate-read support. The sequence 1 production executable lacks that flag. The production test uses its normal CLI interface. Do not treat it as a recursive root, add a flag it does not support, or claim entry into search.

For a wider comparison, recheck the current release, reserve the full budget, qualify the exact plan, and use the standard CLI delivery and evaluation workflow. Preserve missing edits, wrong submissions, lost successes, checks, cost and latency separately. These development families are exposed. Use disjoint families for any independent transfer claim.

## Optional compact review

The [December 17 diagnostic](../results/2026-12-17-luna-prefix.md) applies only to the read-only state-aware C++ work-order adapter. This comparison predates the production default above. For a separate development check, use matching updated Mac and evaluator snapshots, the operator workflow above, a new plan and a fresh output. Prefix the Mac operator command with `CODEBOX_LUNA_REPAIR_PROFILE=review`. With the variable unset or set to `control`, the normal CLI arguments remain in effect. Do not export it globally. This host and controller differ from the archived December 17 production check.

The review option requires the first complete read, edit and successful public check exchange, including the standard check receipt, a real change, matching tool results and no reported findings. Initial drafting, missing edits, corrections, holds, additional turns and unknown formats retain the ordinary instructions. The CLI uses a temporary instructions file and omits unrelated CLI features during that one review. It still receives the full job, files, results and authorized operations. The evaluator checks the profile on each response. A green public example does not establish the full contract. Revalidate the route on format or model changes.

## Lean review reproduction

For the [December 17 follow-up](../results/2026-12-17-lean-review.md), the matching experimental host recognizes `CODEBOX_LUNA_REPAIR_PROFILE=lean`. This applies the same eligibility check as review. It omits the CLI's automatic local skill and environment context, references exact duplicate text inside the request and asks the reviewer to state the limits of the public check. The controller verifies the rendered request using the recorded profile. Keep the variable unset by default. The study missed its median timing condition. Use a fresh signed plan and matching controller for any further comparison.
