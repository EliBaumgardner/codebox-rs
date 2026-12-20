# Archived all-area stress test

**Retired by [the evidence correction](../results/2026-12-19-precision.md).** The allocation below is specific to a discarded alternative. Use [paired development screening](paired-screen.md) for the existing signal and [independent evaluation](winner-study.md) for its separate protections. The commands below reproduce historical work only.

Decision `area-confirmation-20261219`. [Measurements and limits](../results/2026-12-19-acceptance.md) and [objective-specific checks](objectives.md). This policy is for a gain across all six engineering areas. It does not govern a logging repair, a targeted recovery rule, or a release.

## What changed after decision 91

A failed development screen stops inheritance. It does not end the engineering task. Diagnose the failure, try justified alternatives using development evidence, publish contrary results and compare the feasible ones on an equal budget. Keep qualification seeds separate. Follow the [original design](../../reports/Evaluating%20CodeBox%20harness%20improvements.md) for other objectives.

A broad delivery claim must meet all of these conditions.

1. Freeze the original harness H0, parent, child, worker, observer, source, provider, policy, schedule and cost ceiling outside the change. Retire a family across all phases, including lineages. Use one independent verified first attempt per arm per family. A missing or wrong edit fails. An invalid receipt invalidates the comparison.
2. Require all 96 protected controls to retain their successes. The comparison on 128 screening families per area must have nonnegative total net wins. Neither observation can authorize acceptance.
3. Use separate confirmation work. Count child-only wins and parent-only wins independently in each area. At the fixed final look, apply the exact upper binomial tail with probability one half to discordant families. Every area must clear the allocated level. Each must also retain at least the observed H0 pass count. Require at least a two-point net gain overall, within the reservation, without increased cost per verified delivery.
4. Divide 0.05 equally across the recursive and fixed-base lanes. Within each, allocate half to the prespecified first opportunity and divide the rest among the remaining rounds. Do not reuse an unsuccessful look. The six area tests form a conjunction. Under the null that at least one area does not improve, passing all requires passing that true null. This does not give six opportunities to claim success.
5. Check the area with the lowest screening delta first. The confirmation set and final threshold stay fixed. Stop for a hold if even every remaining family winning cannot satisfy that area's sign test or H0 floor. Never accept early. The full-archive audit counts all recorded charges even when an earlier stop was possible.

## Operator

The staged Mac operator is `~/.local/share/codebox-luna/acceptance-dhX1geui`. The isolated evaluator controller is `/home/evaluator/runs/acceptance.dhX1geui/controller` with its own environment in `../venv`. The release and installed Luna pointers are unchanged. Reproduce the historical comparison with the command in [objectives](objectives.md) from the new staging directory. Only the designated evaluator can read the original archive.

The simulation uses the pinned acceptance extra in [pyproject.toml](../pyproject.toml). The PC used Python 3.14.4, NumPy 2.3.5 and SciPy 1.16.3. The statistical operations load these packages on demand. Run inside the isolated environment from eval-train, with fresh output paths.

```sh
python3 -B -m rrsi acceptance-study freeze DESIGN
python3 -B -m rrsi acceptance-study develop DESIGN DESIGN_DIGEST DEVELOPMENT --jobs 6
python3 -B -m rrsi acceptance-study qualify DESIGN DESIGN_DIGEST DEVELOPMENT DEVELOPMENT_DIGEST RESULT --jobs 7
```

The first two commands print their SHA-256 digests. Check for a hold in the command output. The last command reproduces development selection before processing both reserved final ranges. These ranges have been used. Repeating this study is a reproducibility check. Changed assumptions, schedules or code require a new design and new independent qualification ranges. Keep [the original V2 requirements](rrsi-multigen-plan.md) for entry into live search.

The [stored study](../results/2026-12-19-acceptance/qualification.json) uses the filenames below. The top-level proof digest is pinned separately.

```sh
STUDY=results/2026-12-19-acceptance
PROOF=9b2912761a3492c3967bac77a73b0aa0ff8ab21f18e609623afef858ebc8da29
python3 -B -m rrsi.acceptance_audit "$STUDY" "$PROOF" COST_OUTPUT
python3 -B -m rrsi.acceptance_runner "$STUDY" "$PROOF" freeze INPUTS MANIFEST
python3 -B -m rrsi.acceptance_runner "$STUDY" "$PROOF" audit MANIFEST MANIFEST_DIGEST RECEIPTS OUTPUT
```

Use [prepare](../rrsi/acceptance_runner.py) and the [scripted controller exercise](../rrsi/acceptance_audit.py) as the input schema. INPUTS contains horizon, zero-based round_index, identities, cases, per-assignment cap, budget and overhead. Account for setup, builds, proposal, indexing, retrieval, checks, retries, independent assessment and contingency in overhead. Use provider-specific charge data to derive the declared resource. The preflight compares supply with one candidate's worst-case allocation. It cannot authorize a full campaign.

An insufficient result is a decision, not a manifest. Never pass it to audit. The matching receipts must come from an independent evaluator. The lower-level `confirm-delivery` command only consumes normalized observations. It does not validate a study by itself. The runner verifies the proof, cell coverage, identities, allocation, receipt costs and final decision. The [charge audit](../results/2026-12-19-acceptance/cost.json) demonstrates complete and shortened decisions.

## Route checks

Run `python3 -B -m rrsi.route_checks ../target/debug/codebox-rig` from eval-train on Linux after a development build. The fixture uses temporary projects, local CLI stand-ins, a file bridge and local HTTP responses. No service credentials or live model calls are needed. The observer checks attempted actions and returned results against the trace and watches the two test files with inotify. The [48 results](../results/2026-12-19-acceptance/routes.jsonl) are six cases through eight routes. They do not establish billing, repeatability or inference quality. Missing live usage and seed support stay unknown. OpenAI with a custom base URL reaches the local compatible backend. Native OpenAI transport remains covered separately by the Rust request test.

The qualified simulation is insufficient for production. Reopen when a cheaper design keeps the same bounds, or when a disjoint corpus and reservation cover the full procedure and current route evidence is available. Live pilot and production decisions remain separate.
