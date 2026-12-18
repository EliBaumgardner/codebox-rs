# Promoting a CodeBox change on the development PC

For Luna CLI repair tests use the [installed production harness with the state-aware adapter](luna-production.md). The [delivery check](../results/2026-12-17-luna-production.md) establishes integration only. The explicit historical controls and production release rules are unchanged.

A C++ engineer should be able to use a legal default argument without CodeBox sending a correct repair back for another edit. Equally, a syntax exception must never hide an adjacent syntax error. The first deployment contract covers that pair of properties. It makes no claim about the probability that Luna solves a new task.

Read the [release history](../results/README.md) and [first release review](../results/2026-12-16-promotion.md) before resuming. Compare the [recorded packet](../results/2026-12-16-promotion.json) with the operator record and the current installation. The packet is an unsigned request for review. The owner subsequently approved the parser correction and the PC installed it at sequence 1. The [deployment record](../results/2026-12-16-promotion.md#stage-five-deployment) captures that transition. Check current state before acting on historical instructions.

## Five decisions

1. **Development.** Identify the exact change and how a user would observe it. Reproduce the installed binary byte for byte by undoing the [reviewed patch](../results/empty-default.patch) in a temporary source copy. Build the candidate in the same locked offline environment. Freeze the two hashes, source inventory, fixture inputs and policy before scoring. An identical binary or unexplained source change stops the run. For model behavior use the [paired development screen](paired-screen.md) with unchanged runs and the declared family-level looks.
2. **Independent validation.** Run different C++ contexts. The worker has no network and sees the input, one binary and the runner. GCC and Clang run separately from the harness. Both must agree with the declared labels. Repeat each CLI check three times. A missing result, unstable status, changed design or readability verdict, or incorrectly accepted malformed source stops the run. For stochastic behavior the validation winner must be selected on separate families.
3. **Production qualification.** Require the workspace tests, boundaries, both Clippy invocations and evaluator tests. Generate new C++ instances in the evaluator account and require a correction with no new failures. Check both binaries on the same 48 saved repairs. Generated variants exercise distinct grammar contexts, but their templates are visible. They do not estimate transfer to new model tasks. For a model claim require protected retention, a locked finalist, an independent milestone, fresh disjoint private families, known cost and no spend hold. Never give the proposer the private answers.
4. **Canary and recovery.** Replay a historical repair, a real dependency and deliberately broken controls. Run the normal PC launcher before, during and after a private mount of the candidate. No user traffic is moved. Exercise a signed switch, manual rollback and a deliberately failed post-install check in a throwaway installation. Block any unexplained failure. Keep baseline failures visible, including the [raw Luau attribute issue](../../ongoing-issues/macro-attributes-block-native-syntax.md).
5. **Production.** A reviewer inspects the source, evidence, scope and unresolved findings. Approval must identify the exact packet. The evaluator recomputes the decision and signs a time-limited record. The installer verifies its signature, hashes, sequence, parent and reference, checks the stored executable, replaces the release atomically and checks both the binary and launcher. A failed live probe restores the previous release. Existing processes keep their original executable. This operation creates no Git merge.

## Why a score cannot authorize a release

[Regularized recursive self-improvement, Algorithm 2](https://arxiv.org/html/2609.24972v3) uses unchanged-run variation, a running best and additional acceptance checks to advance a search parent. Keep the original reference, development parent, finalist and production pointer distinct. A tolerated exploratory loss cannot ratchet production downward. Search remains disabled until its own readiness requirements pass.

[Harness-Delta Attribution](https://arxiv.org/html/2610.22466v1) separates artifact dependence and extra inference compute from a residual gain. [Rethinking the Evaluation of Harness Evolution](https://arxiv.org/abs/2607.12227) motivates matching budgets and separating search feedback from the final test. The [observed CLI gain](paired-result.md) has 45.2% more reported tokens, three reference overruns per arm and five declining families. It changed a study adapter. Never transfer that evidence to a different executable. Hold it for a cost-controlled comparison and fresh validation.

[EvalPlus](https://arxiv.org/html/2305.01210v2) motivates deliberately difficult negative cases. [Gandalf](https://www.usenix.org/conference/nsdi20/presentation/li) and [Google SRE](https://sre.google/workbook/canarying-releases/) motivate comparing against the incumbent and checking recovery before widening exposure. The private launcher check tests routing and behavior on a single machine. It cannot detect long-term changes in interactive workloads. [Artifact verification](https://slsa.dev/spec/v1.1/verifying-artifacts) motivates binding the evidence to what runs. The developer account still controls the build host and installed path. Signing protects the managed workflow and does not establish independent build provenance or prevent a local owner from bypassing it.

## Operator commands

Use a reviewed workstation copy of `eval-train` with Python 3.11 or later. The operator uses a separate SSH identity with evaluator access. The PC runs the builds and checks. The pilot fixture bundle is in the evaluator account at `~/promotions/fixtures/empty-default`. It contains the pinned Luau include trees, license and historical repair. The frozen repair panel is `runs/luna-cli2.9feElPeC/panel`. Keep those inputs out of the developer checkout.

```sh
python3 release_operator.py --operator eli@llm-server status
python3 release_operator.py --operator eli@llm-server start \
  /home/codebox/src/codebox-rs/eval-train/results/empty-default.patch \
  /tmp/codebox-refactor.zoWqgV/verify \
  sha256:15d74b92f8b474b4eb30c2bf2a742b05727c075828d1c668a0b75b328f39ad04
```

The example above reproduces the original workflow only while the pre-fix executable is live. Do not repeat it against the already promoted release. The checkout must contain the patch already. The example uses the existing RAM-backed verification cache. Check free RAM, temporary storage and disk space first. The build copies a 2.2 GiB release cache temporarily. The verification target used about 6 GiB. The two retained release binaries use about 168 MiB per account. No model copies or concurrent installations are needed. Do not delete the rollback object. A different change needs an independently reviewed evidence contract. The native policy checks the patch digest and the single changed Rust unit.

The command prints the build path, evaluator job and review digest. To repeat only the evaluation with an already verified build use `stage new BUILD_PATH CANDIDATE_SHA256 IMAGE_DIGEST`. Inspect `~/promotions/runs/JOB/review.json` and the corresponding source diff. Review is required by [project methodology](../../docs/EVALUATION_METHODOLOGY.md). Use the required decision only after that review. An ordinary approval cannot accept the two unchanged macro failures. The special decision is limited to that exact pair, proven by both macro and default-argument controls. Any new regression stops even that path.

```sh
python3 release_operator.py --operator eli@llm-server promote "$JOB" "$PACKET" --review "$DECISION"
python3 release_operator.py --operator eli@llm-server status
python3 release_operator.py --operator eli@llm-server rollback "$EXPECTED_LIVE_SHA256"
```

Use rollback only when reverting the expected live release. The signing key stays under the evaluator account. Initial public-key enrollment trusts the configured operator SSH connection. A different key fails enrollment. If transport stops after signing, use `install JOB PACKET` within the one-hour validity period. Never re-sign blindly. Check state first. The next locked operation recovers an interrupted transaction. To request recovery directly run `python3 -m promotion.install recover` under the PC developer account from `eval-train`. Unknown live bytes stop recovery. An ordinary release build or hot reload targeting the managed path can bypass the installer. Avoid those operations during review and deployment. Investigate any digest drift before continuing.

## Evidence boundaries

The deterministic policy accepts one reviewed syntax diff. The compiled campaign policy supports changes to existing Rust sources in the CLI, Rig adapter and runtime. It requires the native parser and all observed gate decisions to stay unchanged. A model adapter does not become an executable because a different build was successful. The statistical entry point in `promotion/pipeline.py` replays the adapter study and cannot sign a release. A compiled candidate uses the separate [campaign integration](../../eval-train/promotion/campaign_gate.py).

## Qualifying the next compiled harness change

1. Use a new, access-controlled evaluator directory `~/promotions/campaigns/NAME`. Freeze the reviewed evaluation code under `controller/eval-train` and keep the held-out cases outside that tree. Pin the quality objective, model revision, low effort, worker image and finite budget. Never use an unreviewed controller from the candidate.
2. Prepare the build with `python3 -m promotion.prepare PATCH DEST --campaign` and run `python3 -m promotion.verify DEST VERIFY_TARGET` in the PC environment. The build must reproduce the current release and preserve the native source. Prepare the evaluator plan with the exact deployable files. Define the incumbent as `baseline` and the reference as `milestone`. Use distinct development, validation and retention families in `plan.json`. Use the same frozen campaign and predeclared costs throughout.
3. Have the evaluator pin `selection` (the fingerprint of the resolved plan), `patch` and `source` (the two corresponding build manifest hashes) in `scope.json`. Use `private/batch.json` with the same selection digest and fresh tasks. Existing selection evidence belongs in `selection/`. The operator must control the plan, task panels and executable paths. The [campaign controller](../../eval-train/eval_suite/campaign.py) locks the finalist and private batch. The release coordinator checks them again on replay.
4. Run `python3 release_operator.py --operator eli@llm-server stage new DEST CANDIDATE_SHA256 IMAGE_DIGEST --campaign NAME`. This can spend the authorized inference budget. It runs missing selection work, validates family, cost and retention evidence, confirms the winner against both controls and checks the same native cases, launcher and rollback. It stops on any hold. Follow the same packet review and activation commands as above.
5. A feasibility check rejects a design that cannot pass the protected-task or held-out bounds even with perfect outcomes. Passing that check does not demonstrate power for a realistic effect. Use the [design study](../../eval-train/EVALUATION_PLAYBOOK.md#design-study) first. The current conservative full-campaign rule can still reject a useful change. Keep inconclusive results and redesign the next experiment prospectively.

The automated integration test scripts the model responses. It exercises a real campaign selection, held-out lock, confirmation and replay, including detection of a missing trial. No new model quality result follows from that test. A native pilot passing cannot unlock model search.
