# How to investigate a C++ harness change

Before interpreting a recursive gain, check the [positive controls](guide/positive-controls.md) and [paired resolution](guide/rrsi.md). Preserve the original planned looks and separate known score increments, unchanged control variation and cost. A quality signal alone grants no deployment authority.

When a provider request lacks a response, distinguish a controller refusal before dispatch from a lost reply. Require a matching refusal receipt for new runs. Keep both invalid and preserve the reservation. Never infer missing edits from an incomplete slot. See the [six-call replay](results/2026-12-17-round-one.md).

On [new signed delivery checks](guide/luna-production.md#verified-delivery), use completion.verified_delivery and report the original grade separately. Review answered failures in both arms even when submissions match. An honest report of an unresolved condition is possible. The [qualification](results/2026-12-17-completion.md) caught two false passes. Keep historical evidence and ongoing local runs tied to their original graders.

For spending limits, read the [signed checkpoint replay](results/2026-12-17-checkpoint.md) and [initial notice pilot](results/2026-12-17-gate-notice.md). Compare the last saved patch with the completed patch, grade independently, count holds and review newly answered failures against the final text. A worker acknowledging a local stop cannot count as a model answer. A completed answer may still overstate what was verified.

For candidate screening read [the fixed-slate design](guide/slate.md) and [budget attribution](guide/slate-budget.md). Include all interrupted starts and price wrong referrals at their confirmation cost. See [where these methods failed](results/2026-12-17-slate.md).

For Luna repairs default to [production with the state-aware recheck adapter](guide/luna-production.md#production-repair-default). Pin the installed bytes, controller, host and task before dispatch. Keep the plain CLI and paired incumbent as controls.

For validation and regression research follow the [locked offline comparison](guide/rrsi-validation.md). The [replication](results/2026-12-17-luna-validation.md) separates visible vetoes from undetected damage. Reproduce the older design from its own frozen copy.

For recursive search, first check [the current decision](guide/decisions.md) and [entry plan](guide/rrsi-entry-plan.md). Follow the [version 2 operating guide](guide/rrsi.md) for qualification and unchanged-root receipts. The [pilot design](results/2026-12-16-rrsi-v2.md) failed sensitivity.

Use this guide when another agent asks whether the harness solves more real work, preserves working tasks or uses fewer tokens. The [evaluation protocol](../docs/EVALUATION_METHODOLOGY.md) defines the decision rules. The [project procedures](../AGENT_PROCEDURES.md) define how to investigate and change this repository.

For a change intended for the PC launcher, follow the [promotion procedure](guide/promotion.md) and keep the original build available through canary and rollback.

Start with [the workload decisions](guide/decisions.md) and [the evaluation guide](guide/README.md). Describe the C++ work that exercises the proposed change before choosing a method.

## Local repair checks after the December 17 overnight run

Use a new evaluator snapshot and run ID. Include the full efficiency package, luna/completion.py, luna/lifetime.py and promotion/common.py. Preserve the original panel, public example and private tests. The local delivery runner enables additional checks on scored repairs. It leaves setup probes separate. Use the [worker and grading procedure](guide/token-optimization.md#local-repair-recovery-and-verification) and review every answered failure. A held run remains incomplete even if the recorded prefix is usable for diagnosis.

## Reproducing local delivery diagnostics

Use [the PC protocol and evidence](guide/token-optimization.md#delivery-diagnostic) on a separate controller snapshot as the evaluator. Only use qualified development tasks. With `CODEBOX_EVAL_DESKTOP=1`, run `python3 local_delivery.py SOURCE BASELINE BINARY OUT --preflight` to validate the previous study directory, completed local baseline directory, new executable and profiles. Verify the model file against the baseline digest on the operator host. Use the same command without `--preflight` for the measured run. The runner holds the desktop lock. Use a distinct output directory and `--mode followup` for the independent recovery and timing comparison. Replay the receipts with `python3 local_delivery_report.py OUT --source SOURCE --save SUMMARY.json`. Run the report on BASELINE without `--source` for the original timing evidence. A held slot stays reserved.

The optional `--mode correction` uses two 804-token controls and one 804-token candidate with a single conditional repair. The worker accepts only named C++ files and the task's protected `sh check.sh`. Use one prompt and the isolated image. Do not reuse the stopped follow-up directory. See the [actual results](results/2026-12-16-local-delivery.md).

Use `--mode focused --reference-binary PREVIOUS` in a new directory to compare the earlier and revised conditional workers on the same 804-token profile. Both arms must enable conditional checking. The same unscored probe instructs both setup arms to read the header before editing, since search alone can bypass the reserve. Confirm real activation and independent on-disk changes from the receipts. See [the evaluation notes](guide/token-optimization.md#focused-first-edit).

For required source delivery use `--mode required` in a fresh study. The two controls keep the 804-token reserve. The candidate uses [required-edit.toml](turn_profiles/required-edit.toml). All arms use the public check. The candidate requires an actual source mutation, and can correct a distinct subsequent failure. Always audit the final on-disk content independently and include failed and missing attempts. See the [implementation record](results/2026-12-17-required-edit.md) for the limits of the earlier checks.

## Start with the user's decision

State what the user could safely do if the result was positive. Then write down one observation that would make you recommend keeping the incumbent. Do this before reading scores.

For example, a shorter directory listing is useful only if the agent still finds the relevant files. A production change also needs successful builds and tests and preservation of prior work. For budgeted objectives enforce the declared token rules. For local accuracy log token use and enforce the context and time limits. A single successful replay can demonstrate a mechanism. A release claim requires independent evidence.

Save a short protocol beside the run. Fill in every line, including the conditions for stopping.

```text
Question and decision
Scope and explicit non-claims
Incumbent, candidate and the single intended difference
Model digest, template, generation settings and context length
Evaluator revision, binary hashes, image ID, compiler and profiles
Sampling frame, task families, exclusions and contamination risks
Primary outcome, per-task protections and cost ceilings
Attempts, order seed, timeouts, retry policy and stopping rule
Prior evidence, conditions that transfer, and remaining unknowns
Smallest worthwhile gain, loss bounds, error targets and source of each choice
Feasibility, measured or simulated sensitivity, and what would cancel the run
Independent checks, evidence owner and private confirmation plan
What would change the recommendation
```

Write the most plausible competing explanation beside your hypothesis. For example, a token reduction could come from finding code faster, losing tools through chat routing, or terminating without an edit. Pick a check that distinguishes those possibilities.

## Before forming a hypothesis

The [December 17 correction](results/2026-12-17-discovery.md) applies before the first simulation as well as before a live trial. Start with the engineering decision and competing explanations. Review relevant prior work and search beyond it. Choose sources by the question they settle, with no rule excluding older work. Compare the strongest different methods on the same outcome, unit, actual cost, independence, available signals and likely failures. Check the primary methods and limitations, contrary empirical results, implementation and practice. State which findings rule an option out and what remains unknown. A bibliography added after testing does not satisfy this step.

1. Inspect an actual success, a failure and their counterexamples. Distinguish whether a good proposal existed, whether the evaluator saw the change, whether it transferred, and whether the winning candidate could meet every deployment condition.
2. Locate the earliest state that a candidate can change. Identify eligible cases with information available before that action. Establish the maximum number of additional passes it could create on those records, and whether the grader notices that behavior. Report the remaining population too. For the frozen Luna evidence, use `python3 paired_opportunities.py INPUTS INVENTORY OUT` with the [archived inputs](guide/luna-branches.md) and a new file. The output is descriptive. Never use eventual failures as an online trigger.
3. Choose the evidence that would discriminate among explanations. Include an alternative that changes no harness behavior and an example that could make the proposed method give a confident wrong answer. Rule out designs whose spend, headroom, oracle, independence or protection requirements are untenable.
4. Only then derive a falsifiable prediction, a comparison with the best credible alternative, a decision rule and a stopping condition. Freeze these before scoring. Preserve exploratory results separately. New independent seeds cannot fix assumptions contradicted by the actual task.

## Research a mechanism before copying a technique

1. Trace the actual invocation from the CLI through the turn policy, tool request, worker and grader. Read a successful and a failed trace alongside the submitted files. Record code locations and run IDs. Label conclusions as observed, inferred or still untested.
2. Search for original papers, benchmark repositories and provider specifications. Read the method, sampled population, baseline, unit of analysis, budgets and failure definitions. Check revisions and contradictory results. An abstract is a starting point.
3. Keep a short note for each relevant source. Record its link and version, what it measured, how it could be wrong, what transfers to this harness and the local experiment needed to check it. Distinguish a paper's findings from your engineering choices.
4. Reproduce a small positive case and a counterexample. Read the actual verdict, diff and provider usage. If a result looks implausible, check the grader and transport first. Preserve the old run when fixing either. Give the replacement experiment a new identity.

Useful starting points and their limits follow.

| Research | Local application | Limit |
|---|---|---|
| [EvalPlus](https://arxiv.org/abs/2305.01210) | Try plausible incorrect solutions against hidden checks and expand edge cases. | Function tests alone cannot establish repository integration. |
| [SWE-bench](https://arxiv.org/abs/2310.06770) | Start from a real pre-fix revision, reproduce the issue and protect existing behavior. | Its project distribution does not establish C++ coverage. |
| [Reliability across repeated agent trials](https://arxiv.org/abs/2406.12045) | Report how often every attempt succeeds and check persistent state after follow-ups. | Repeated attempts on one task share that task's difficulty. |
| [AI Agents That Matter](https://arxiv.org/abs/2407.01502) | Compare quality and total cost under common budgets and keep simple controls. | Token counts do not imply equal latency or dollar cost across providers. |
| [Adaptive data analysis and holdout reuse](https://arxiv.org/abs/1506.02629) | Restrict selection feedback and reserve fresh private confirmation families. | A file named heldout can already be contaminated. |

Use training, validation and test separation for harness search. Treat the harness as a black-box program. Compiler verdicts and discrete prompt or tool changes supply observations. There is no gradient through a compile failure or a file edit. Try a bounded change, measure the paired difference on development tasks, and record the rejection as well as the wins. Repeated proposals can overfit just like repeated model selection. Keep a frozen incumbent and an older milestone to detect accumulated losses.

## Design study

Before booking the model, read the [decision log](evaluation_decisions.json) and [December 15 sensitivity study](results/2026-12-15-design-study.md). Append a dated decision after a study, including negative results, the evidence path, affected task IDs and what would reopen the decision. Keep older entries intact. Update the review logic and its tests when reversing a retirement. Review development IDs in the frozen controller plan before using it again. Check renamed tasks and related families manually. This offline command exits unsuccessfully if even one retired ID is in development. It does not change the live controller.

Run from the active PC checkout in `eval-train` with Python 3.12 or later. Use fresh output paths. The plan for review and paired replay is the resolved plan containing task IDs, families and splits. For a proposed launch, construct that plan with the controller's `campaign.plan_from` before scheduling. The raw launch template only has paths.

```bash
python3 simulate_evaluation.py --review-plan /path/to/plan.json --out review.json
python3 simulate_evaluation.py --design study.json --out simulation.json
python3 simulate_evaluation.py --summary /path/to/comparison-summary.json --frozen-plan /path/to/plan.json --out replay.json
```

Use a matching saved comparison per intervention. Record candidate identity and verify the binary, profiles, revision, task order and environment against the original archive. The summary alone cannot establish those identities. Its control and probe each supply `taskPairs` keyed by development ID, one ordered list of baseline and arm outcomes per task. Values are zero, one or null. The commands check common IDs, matching baselines and repeat counts. With a matching plan, complete comparisons get descriptive paired bootstrap intervals from 10,000 draws of whole families, averaging tasks within family. With a missing grade or flagged invalid record the replay withholds intervals. With only a summary, replace `--frozen-plan PATH` with `--repeats N` to obtain descriptive counts only. Never fill in missing outcomes.

To explore another design, copy [study.json](study.json) and record a new seed and rationale. Each scenario samples one case per independent family. Each stratum specifies its population share, baseline success probability and candidate success probability. Every matched attempt includes the baseline, an identical copy and the candidate. By default the outcomes are independent conditional on stratum. The optional `shared` probability gives all three arms a common uniform draw on an attempt. The independent per-attempt `invalid` probability invalidates the entire experiment if any attempt fails to yield evidence. One retention case has its own baseline and candidate probabilities. All rates use all simulated experiments as the denominator.

Compare only scenarios with the same assumptions within a group. The shortlist minimizes the three-arm attempt count among designs whose paired detection lower bound and identical-copy false alarm upper bound meet the example criteria. A null entry means no tested design qualified. One-repeat designs compare allocation efficiency only. The controller requires at least three repeats. The example screens for 80% detection and uses 6.5% as a Monte Carlo warning limit around a nominal 5% test. These are illustrative planning choices. Specify acceptable errors, worthwhile benefit and budget for the actual decision before collecting data. Confirm any chosen design with independent inputs and seeds. No simulation produces a readiness receipt.

### Construct development repairs

Generate on a machine with the pinned SequenceTree history. Use a fresh private directory. The builder reads committed blobs only. Transfer the resulting directory intact to the PC development account. The audit compiles and executes code natively. Run it only on the trusted unmodified output of this builder. Use the isolated grader for any model submissions.

```bash
python3 build_repair_panel.py /path/to/SequenceTree /fresh/path/panel
python3 audit_repair_panel.py /fresh/path/panel /fresh/path/audit
```

Use the task lists in `single.json` and `session.json` separately, resolving folder paths relative to the panel. Only the workspace and prompt go to the solver. Keep hidden checks, alternative patches, solutions, follow-ups until their turn and all audit evidence outside the solver. The two traversal cases share a starting revision and family. Never count them as independent or split them across selection and confirmation. A native pass is a fixture check. Require independent qualification in the pinned worker before inference.

## Decide whether another run can change the decision

1. Write the claim and its unit before opening the results. A fixed-set repeatability estimate, a development improvement and a benefit on future requests answer different questions. For each method record its primary citation, version, relevant section, sample, outcome, uncertainty, limits and local test. Follow references through to the original experimental method. Check the implementation. Record disagreements and null results.
2. Start from the [December 15 replay](results/2026-12-15-calibration-review.md). Reconcile every reservation with authorization, outcome, cost and independent grade. Audit invalid evidence first. Separate changes in model, template, harness, worker, verifier, time or concurrency. Check randomized order and time drift. Keep incomplete trials visible. Do not add repeats until a desired outcome appears.
3. Build a sampling frame from real requests before viewing candidate scores. Classify work by failure mechanism and workflow. Group related changes and follow-ups before splitting. Compare earlier outcomes with a later block to see whether difficulty persists. Keep a challenge set for diagnosis and a separate representative sample including easy work. Document the real mix, sample counts and omitted categories. The controller averages families equally. Any request-frequency weighting is a separate estimate.
4. Select a mechanism from traces. Replay it on both successes and failures. Require evidence it actually changes the intended intermediate behavior before testing final correctness. For a repair, test the old revision, a reference fix, another valid solution and a plausible broken edit. Use private behavior checks and protect earlier successes. Classify fixture failures separately. Do not create difficulty by hiding requirements, shrinking context or forcing timeouts.
5. Follow [feasibility before inference](../docs/EVALUATION_METHODOLOGY.md#feasibility-before-inference). If no comparable evidence exists, first collect only the development observations needed to estimate missing quantities. Fix the sampling rule, comparison, maximum spend and stopping condition up front. Never count the cases selected for their results as independent confirmation. Record a decision to stop when the evidence cannot justify scaling up.

### What the source papers support

- [Google RRSI, sections 3 and 4 and appendices B, D and E](https://arxiv.org/html/2609.24972v3) measures a noise tolerance from unchanged runs, compares against a running best, then checks transfer. Its three-pass tolerance belongs to its coding benchmark. Its paired task bootstrap and repeated search measure different uncertainties. Its cost and novelty terms do not certify local accuracy.
- [Evo-Bench, section 4](https://arxiv.org/pdf/2608.09096#page=6) measured 2,329 tasks across 12 auxiliary harnesses. It compared each task's score with each harness's performance on the other tasks, then sampled by difficulty. With enough independently varied harnesses, exclude the entire related family from the comparison and verify on a separate block. Two identical builds cannot estimate this relationship. These were different domains. Treat sensitivity as a development diagnostic.
- [Terminal-Bench, section 2.3](https://arxiv.org/pdf/2601.11868#page=4) audits solvability and shortcuts. [SWE-bench](https://arxiv.org/pdf/2310.06770#page=21) checks repair and preservation together. [GDPval](https://arxiv.org/html/2510.04374v1) checks activity coverage against actual work. Use each for its stated question.
- [Meta-Harness](https://arxiv.org/pdf/2603.28052) makes earlier development traces available for diagnosis. [Dwork et al.](https://arxiv.org/abs/1506.02629) explain why repeated feedback on a holdout compromises generalization. Keep the archive separate from selection and confirmation.
- Supplementary statistics from [Miller, section 5](https://arxiv.org/html/2411.00640v1) and [On Randomness in Agentic Evals](https://arxiv.org/pdf/2602.07150) support paired comparisons and power planning. The latter studied 60,000 SWE-bench Verified trajectories. Use local estimates for local experiments.

## Build the panel and challenge the grader

Sample from the user's actual mix of builds, debugging, API changes, refactors, concurrency, performance and multi-turn work. Include easy anchors, typical jobs, difficult jobs and previously solved tasks. Report gaps in that mix. A balanced diagnostic set does not estimate the user's overall success rate without workload weights.

- Group related commits, near-duplicate prompts, one repository's closely related subsystems and every turn of an episode before splitting. Keep a family in one partition. Manually review semantic overlap beyond the loader's exact file checks.
- Use `evolve` for diagnosis and proposal feedback. Use `retention` for predeclared protections with documented successes. A retention label alone proves nothing. Use `val` for selection. Store fresh `heldout` cases outside the checkout, synced directories and automated proposer's account. Retire revealed confirmation data.
- For a real session, record the clean start revision, prompt, allowed paths, original successful patch, environment, independent tests and provenance. Verify the fix from the original starting state. Curate an independent task before a future campaign. Never relabel a validation success to fill an empty retention set.
- Run the unmodified workspace, reference fix, a different correct implementation and at least one realistic broken implementation. Check deletions, forbidden edits and missing tests. An unchanged tree must fail, valid alternatives must pass and the broken version must fail for the intended reason. Inspect compiler output. A missing build dependency is an infrastructure problem.
- Test boundaries explicitly. Include zero, overflow and aliasing for data transforms, two translation units for header linkage, shared state under concurrent callers and earlier behavior after a follow-up. A passing thread stress test cannot prove race freedom. Counting calls to one allocator covers only the observed path.
- For large projects, use the repository's independent build and regression suite. Do not extrapolate a single header repair to a repository-scale feature.

## Qualify fresh C++ components

See the [research and first run](guide/fresh-repairs.md). From this directory on a machine with SequenceTree at `e637b7e` and Kit-Cat at `2e1b94d` and their history, run `python3 build_cpp_components.py /path/to/repositories /fresh/components`. The builder reads Git objects. Only the grader receives the hidden checks and reference. The two Kit-Cat components use reduced interfaces, including a deterministic message timer. They cannot establish production realtime behavior.

Use a new output directory and append `--repairs` for the separate historical playback cases. SequenceTree needs both `45ce31c` and `657d03d`. The player uses Kit-Cat revisions `c8b9375` and `2e1b94d`. Only the selected methods and necessary interfaces are present. The [design](guide/fresh-repairs.md) records when and why these were chosen.

Use a fresh evaluator snapshot. From its eval-train directory run `python3 check_cpp_components.py /fresh/components "$IMAGE_ID" /fresh/verification` with the pinned worker image digest. Each incomplete fix must pass the public check and fail independent grading. A different correct implementation must pass. Use the resulting tasks.json entries with the [paired baseline procedure](guide/local-baseline.md). Keep these exposed components on development only.

## Paired development decisions

Use the [paired procedure](guide/paired-screen.md) for the new state-aware CLI adapter. A paired development result cannot replace the calibration and independent selection steps below. Preserve the original baseline across future proposals, control all planned comparisons and keep protected failures visible. Never use a stalled or interrupted run as a positive signal.

## Luna Low study

Use the [five-phase controller](guide/luna-workflow.md) for the current run. The twelve exposed cases are out of development. Preserve the original protocol and account for every assignment, including the adjudication and the actual wall time. The CLI token reference is checked between calls and a call in progress can overshoot.

Follow the [implementation plan](guide/luna-implementation.md), [panel controls](guide/luna-panel.md) and [operator steps](guide/luna-execution.md). The desktop commands below remain specific to their configured providers. Log both the unchanged-build difference and the difference from the selected control. For the CLI study use plain Codex CLI as the reference. Read the [observed delivery failures](guide/luna-cli-results.md) before repeating any work. Keep their interpretations separate.

Use [paired differences](https://arxiv.org/html/2411.00640v1#S4.SS2) for common tasks and [repeated runs](https://arxiv.org/abs/2602.07150) to measure this workflow's noise. Estimate a single panel run's conditional variance by summing within-task sample variances and dividing by the squared family count for one independent task per equally weighted family. For two independent three-repeat means multiply that variance by 2/3. Compare with observed paired block differences. Investigate dependence, order and drift before relying on this approximation.

At 48 families and three draws per arm, independent Bernoulli outcomes near 50% give a difference standard error of about 5.9 percentage points. A one-sided 5% normal test needs roughly 15 points for 80% power under those assumptions. This sizes a first measurement of variation. It cannot promise detection of small gains. See the [earlier simulation](results/2026-12-15-design-study.md). Its 48-family paired test detected 46.2% of ten-point gains and 95.4% of twenty-point gains. The production screen accepted none of the latter.

After publishing the baseline, use measured task variation to model no change, harm and gains of 2, 5, 10, 15 and 20 points. Include targeted gains and realistic delivery losses, provider costs and protected work. Test the full rule and paired diagnostic separately. Report false alarms, detection, inconclusive outcomes and minimum detectable gain at each budget. For planning, ask if one additional correct repair per ten requests is detectable at 80% power with at most 5% false alarms. This is a proposed planning target, not an adoption threshold. Check uncertainty and independent seeds. If the full rule fails, report which veto binds and evaluate alternatives offline before another live comparison.

For a later change freeze one intervention, the minimum worthwhile effect, protected loss limits and budget first. Run a contemporaneous incumbent, identical copy and candidate. Report the paired estimate and interval. A result compatible with both no gain and useful gain is inconclusive. Require the lower bound to exceed the agreed benefit for a claim of practical improvement. Apply the existing cost, retention, calibration and private confirmation rules separately.

## Collect a baseline before proposing changes

For code repair report three disjoint outcomes per arm and task. `pass` and `fail` grade submitted changes. `missing_edit` means there was no net edit to grade. List invalid attempts separately. Check `submitted_accuracy` and `submission_rate` alongside `success_per_attempt`. Inspect `context_restart` in the trace and `response_outcome` in the run output. A passing file can coexist with a failed handoff.

For the refactoring worker extend the existing image using `docker/Dockerfile.refactor`. Build in an empty directory containing that Dockerfile and a `wheels/` directory. Use the CodeBox wheel from the sibling Python repository and the Linux CPython 3.12 wheels for tree-sitter 0.25.2, tree-sitter-cpp 0.23.4, libclang 18.1.1 and clang-format 18.1.8. Run `docker build --network=none -f Dockerfile.refactor -t codebox-eval-worker:continuation .` and pin the resulting image ID. Keep the existing user, capability and network restrictions. Confirm a real extraction and compile under the solver UID. The old image lacks the commands. No model rerun on a different image may be appended to its results.

Run from `eval-train/` in the evaluator checkout. Use a Linux harness binary compatible with the local worker image, Docker and Python 3.12 or later. The example requires a dedicated local Ollama server with the named model installed. Verify the binary path and image first. The example selects four public tasks, three attempts each and normal routing.

```bash
docker image inspect codebox-eval-worker:continuation --format '{{.Id}}'
python3 - <<'PY'
import json
import urllib.request
from pathlib import Path

p = json.loads(Path("baseline.example.json").read_text())
with urllib.request.urlopen("http://127.0.0.1:11434/api/tags", timeout=10) as r:
    models = json.load(r)["models"]
p["revision"] = next(m["digest"] for m in models if m["name"] == p["model"])
for item in p["tasks"]:
    item["folder"] = str(Path(item["folder"]).resolve(strict=True))
arm = p["arms"]["baseline"]
arm["binary"] = str(Path(arm["binary"]).resolve(strict=True))
folder = Path("artifacts/incumbent")
folder.mkdir(parents=True, exist_ok=False)
(folder / "input.json").write_text(json.dumps(p, indent=2))
PY
python3 run_eval.py baseline --plan artifacts/incumbent/input.json --out artifacts/incumbent/run
```

Keep the model bytes and template fixed behind the endpoint. A plan's model name cannot detect provider-side changes. The order seed shuffles trials and does not seed generation. Do not run competing inference jobs on the same server. Confirm the requested reasoning and output settings work on this exact variant.

The baseline command accepts one isolated arm, zero retries and development or retention tasks. Use separate plans for single prompts and sessions. For a controlled coding diagnostic, set the arm's `profile` to the absolute path of [coding.toml](turn_profiles/coding.toml) and use a fresh output directory. Preserve the ordinary-routing results. A profile that forces code mode changes what you measured. [coding-recovery.toml](turn_profiles/coding-recovery.toml) is `coding.toml` with the `header_link` and `cut_off_recovery` checks named beside the write checks, and [recovery.toml](turn_profiles/recovery.toml) names the same checks under ordinary routing. [verification.toml](turn_profiles/verification.toml) is `recovery.toml` with the `boundary_cases` check. Run each as its own arm against the current candidate and never as the baseline.

To resume, repeat only the final command with the same inputs. Never delete failed rows to obtain a better score. If the runner reports incomplete evidence, inspect the individual records. A successful process exit means the baseline finished with complete evidence. It does not indicate a useful model.

## When inference runs on the desktop

Run `llmServer status` before scheduling work. Check the active model revision and reported context with the server operator. A service alias such as `coder` can change. Check one short streaming request for a final usage record before counting any trials. A service being reachable does not establish that it accepts the tool schema. Record the server build, model hash, template, worker image and hardware where available.

Use the provider's authorized client for authentication. The example above assumes an unauthenticated loopback endpoint. For the desktop, an evaluator-side transport must authenticate only the intended inference endpoint. Keep credentials out of plans, prompts, repository files, trial logs and solver environments. Do not send reference solutions, hidden checks, private holdouts or unrelated project material to the model.

Keep inference and verification separate. If the same frozen binary cannot run on a different CPU architecture, leave the solver and grader on their original host and change only the inference endpoint. Record where each part ran. Separate results when hardware, model variant, tool routing or budget changes. A desktop with a longer deadline cannot establish a speedup over a smaller local model.

Check free disk space on both ends before downloading a model. Leave headroom for swap, builds, Docker and trial snapshots. Store new files in a dedicated directory. When relocating them, verify the destination against a source checksum manifest before removing the temporary local copy. Log interrupted writes as incomplete. Resume with the saved reservation and keep the original usage ledger.

For tasks with short checks, measure successful command durations and set `shell_timeout` in whole seconds below `timeout` in a new plan. Verify every frozen binary honors `CODEBOX_EVAL_SHELL_SECONDS` with a sleeping command and an output flood before comparing arms. This option limits combined shell output to 50 KiB and requires Bash and coreutils. Leave it out for workloads that need unrestricted build logs. Keep any earlier timeout in its original run.

## Read the evidence in order

1. Check `plan.json`, `controls/` and the exact number of reserved and completed trials. Check model identity, prompts, worker, tool permissions and budgets. Explain every exclusion.
2. In `trials/<task>.<repeat>.baseline/0/`, read `trace.jsonl`, `submission/`, `verifier.log`, `usage.jsonl` and `result.json` together. Verify actual edits and checkpoint snapshots. Inspect one apparent win, one loss and the highest-cost case. If a case is missing, say so.
3. Read `baseline.json`. Report verified successes divided by all scheduled attempts, each task's successes out of the same repeat count, and how many tasks passed every repeat. For incomplete runs, report verified counts and missing outcomes separately. Keep observed partial tokens as a lower bound. The runner withholds tokens per success if evidence is incomplete or no task passed.
4. Check `positives.json`. It indexes independently regraded passing retention attempts. Require repeated success before describing a task as stable. Three successes out of three are a pilot observation, not a guarantee. Count distinct families when reasoning about generalization.
5. Compare traces to the actual failure. If the agent gave a good answer but made no edit, the coding case failed. If it produced the correct fix and the grader rejected it, quarantine the fixture and rerun every affected arm after repair. If the agent timed out, count the failure under that budget and preserve any unknown usage.

**Cost example.** The December 12 small-model ordinary-routing run produced one correct ticket fix in twelve attempts. The passing attempt used 10,722 tokens. The panel consumed 59,213 tokens, so cost per verified success was 59,213. The ticket task passed once in three tries. No task passed all three. Treating the successful trace as a complete baseline would hide both the failures and most of the cost.

**Grader example.** A desktop run fixed the numeric behavior of a header in all three attempts but removed `inline` each time. A second source file exposed duplicate definitions in all three. A separate mixed-input test rejected the evaluator's own peak solution because infinity won over finite values. Preserve both counterexamples. Verify that the old solution fails for the predicted reason and a different correct implementation passes. Keep the original ledger, record a separate replay, and start a fresh campaign for any decision. See the [experiment record](guide/decisions.md).

## Decide whether to search

The following manual calibration steps apply to the historical and fixed-base campaign paths. Version 2 recursive work follows [the current gate](guide/rrsi.md).

First check that the grader can separate a useful candidate from a no-op, an expensive gain, a cheaper failure and a gain hiding one protected loss. Then measure a manual candidate and an identical copy of the incumbent on the same frozen inputs. Use the [calibration command and exact decision rules](../docs/EVALUATION_METHODOLOGY.md#calibration-before-search). Repeated successes and failures provide the signal needed for a comparison. A panel at the floor or ceiling cannot demonstrate useful discrimination on quality.

Check whether the decision is even possible. For the current one-sided sign screen at 0.05, four independent wins with no losses have tail probability 1/16. Five have 1/32. If only three development families have any room to improve, even perfect improvements on those three cannot clear the screen. More repeats of those families measure reliability. They do not add independent families. Before a new experiment, sample more distinct tasks of appropriate difficulty from the intended workload. Keep the previous cases and do not lower the threshold in response to scores.

A successful baseline never authorizes automated search by itself. Only the independent controller may score, select and recommend review. Keep the proposer away from hidden checks, reference patches, retention feedback and selection outcomes. Preserve all attempted changes and costs. An observed per-task loss blocks selection even when the average improves.

For a paired comparison, report family-weighted first-attempt success, all-repeat success, every lost task, provider input plus output tokens across all attempts, cost per success and uncertainty. Distinguish an observed tie from supported non-regression. Keep the incumbent when evidence is insufficient.

## Hand off a reproducible decision

Write what changed in behavior, whether that helps the user, and what follows. Include the frozen plan and evaluator hashes, raw evidence location, exact commands, provider settings, failed controls, per-task results, any departures from the original plan and what the run cannot show. Identify the next experiment that could change your conclusion. Keep private artifacts and credentials out of the repository.
