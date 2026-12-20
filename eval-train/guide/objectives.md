# Evaluating a harness change by its objective

Decision `objective-shadow-20261219`. [Evidence and limitations](../results/2026-12-19-objectives.md) and [the design](../../reports/Evaluating%20CodeBox%20harness%20improvements.md). The study is offline. The new commands cannot select a parent or install a release.

The [all-area design](acceptance.md) was retired after the [evidence audit](../results/2026-12-19-precision.md). Preserve the established paired development signal and separate protection checks. The [Linux route checks](../results/2026-12-19-acceptance.md#real-integration) extend the original transport matrix to six scripted file operations on each of eight routes. Only the laboratory controls are verified. Other objectives retain their own evidence requirements.

## Read the decision 89 comparison

On the Mac use the staged operator, whose controller path is relative to its own installation. Supply the configured evaluator operator SSH destination in `HOST`. The archive path below belongs to the evaluator. Do not grant the developer access to its contents.

```sh
cd "$HOME/.local/share/codebox-luna/shadow-h7nYV2TS"
python3 -B drive_rrsi.py "$HOST" objective-report /home/evaluator/runs/luna-bench.3hmWYLTR
```

On the evaluator the equivalent command from the staged controller is `python3 -B -m rrsi objective-report ARCHIVE`. The [saved output](../results/2026-12-19-objectives/report.json) omits the outer progress envelope. The original files remain unchanged. Index time varies. Verify the operator manifest, controller location, archive fingerprint and observer counts before interpreting results. A hold containing an evidence error means no score.

## Register and score a change

1. Use [objectives.freeze](../rrsi/objectives.py) from the evaluator with reviewed before and after maps of changed files, the proposal and the evaluator bindings. Compare the actual active configuration. Only registered source files or a single situation change are supported. Reject a mixed diff and split it for review. File membership is a coarse intake check. A reviewer still has to establish that a patch inside a file has the declared scope. No model may submit a source window as a situation message.
2. The proposal names mechanism, prediction, alternative, risk and falsifier. A rule also names the situation and message. The controller assigns the objective. `rule_generation.py propose` writes `objective.json` beside its accepted rule. The local generation driver records the effective parent profile and candidate profile under `objective-N.json`. A partial lock lists missing bindings. It cannot establish a claim. Stored proposal pricing remains a historical development estimate.
3. Create the case manifest using [case_manifest](../rrsi/case_selection.py). Supply family and shared lineage identifiers before splitting. Include controls, protected cases and all affected paths. Freeze the schedule with one assignment per family, the expected state, area, stratum and protected status. Retain nonactivations. Keep validation and confirmation separate from development. Neither retrieved examples nor case grades go into the solver. Never send a private prompt to a ranker.
4. Pin all fields in `BINDINGS`, including the reason for each threshold and what would change it. Under `limits` reserve every phase named in `PHASES` in the same declared resource, the overall ceiling and the paired limit. For stochastic work lock `margins.effect`, `margins.quality` and any required `margins.saving`. Include the number of opportunities across hypotheses, candidates and looks. Retain the digest outside the candidate's writable tree. Write once with `objectives.save`. Any amendment starts a different comparison.
5. Use `python3 -B -m rrsi objective-score LOCK DIGEST OBSERVATIONS`. Each array item contains the assignment and a parent and child, each with evaluator-owned observer and outcome objects. See [the logging contract example](../tests/test_objectives.py) and [controls](../rrsi/objective_fixtures.py) for fields. The command expects already audited observations. Only the emitted log may come directly from the proposed logger. No model narrative is evidence. Missing receipts or amounts invalidate the observation. A known missing log record fails a healthy observation. Deterministic success requires a reproduced defect, all negative controls, preserved behavior and a complete reservation.
6. For stochastic comparisons use one fixed final look. `planning_power` sums win/loss/tie probabilities with a stated conditional guard survival assumption. Model correlated guards separately. `paired_counts` reports incomplete work and withholds estimates on partial samples. The conservative Hoeffding interval uses independent family differences in the range from minus one to one. A process or efficiency claim needs a lower quality bound above the negative margin. An observed protected loss can block it even when the aggregate improves. Require separate transfer, agreement with whole runs, validation and sealed confirmation before any inheritance discussion.

## Fresh parent comparison

The legacy `stored` default remains reproducible. The opt-in `--baseline parent` path needs a complete, verified parent replay via `--parent-replay`, the child replay via `--sequential`, `--bank`, `--record`, `--pair-parent 1`, a fixed seed and the fixed test and allowances. Sampling, resumption, repeat votes and early acceptance are unavailable here. Use the same decision options at adjudication. The comparison lock precedes dispatch. A stored bank without complete observer or handoff metadata may need a new record. Do not run a new generation on the December 19 budget.

Only affected cases get twins. The controller randomizes arm order with a one-case maximum imbalance in the planned schedule. Verify every prefix, both final statuses and charges, account for repeated work and keep protected stored successes separate. An unchanged case contributes equal runtime price to both projections and no new inference charge. The runtime figures include reused prefix cost. Evaluation spend excludes those prefixes. Do not infer a working check or guard from matching prompt bytes. For the live solver, a bank and replay only establish what their observers can see.

## Route capability matrix

| Route | Evidence exercised here | Seed, metering and limits |
|---|---|---|
| Luna through the state-aware CLI | Archived prompt, tool trace, usage and handoff audit plus scripted call receipts | No provider seed. Fresh input, cached input, output and time available. The worker trace cannot independently certify its own logger. |
| Local coder and compatible kernel HTTP routes | Scripted streaming and nonstreaming transport, replay, seeded divergence and common observer | Use a seed only where supported. The proxy observes calls and final files. Missing cache counts invalidate complete cost claims. |
| Claude CLI | Existing Rust native tool, resume, usage and error-envelope controls | No new independent end-to-end objective receipt or verified seed. Unsupported for new claims. |
| Gemini CLI, Antigravity CLI and desktop bridge | Existing Rust parsing, continuation or bridge controls | No verified same-state pairing, complete event stream or common meter for these routes. Unsupported. |
| Direct Anthropic, Gemini and other API backends | Existing request construction and cache tests | No new provider dispatch. Provider-specific usage and seed behavior require separate adapter evidence. Unsupported until verified. |

The two call-record formats were tested offline. A scripted transport does not certify every model behind it. A missing capability remains unknown. Do not impute a zero or reuse another route's observations.

## Development stress and rollback

From the active PC checkout's `eval-train` directory, use fresh output names.

```sh
python3 -B -m rrsi objective-design DESIGN
python3 -B -m rrsi objective-study DESIGN DIGEST OUTPUT
```

Use the digest printed at freeze. Source drift or a changed design fails verification. Replaying this design repeats development seeds. Keep fresh qualification seeds closed. The [simulation](../rrsi/simulation.py) and [controller](../rrsi/controller.py) share the fixed nomination test. The simulator approximates a search with equal synthetic budgets. It does not reproduce provider behavior or the full live price rule.

The staged Mac directory points to `/home/evaluator/runs/objective-shadow.h7nYV2TS/controller`. The existing production pair is unchanged. [bench_pair.rehearse](../rrsi/bench_pair.py) swaps a disposable local symlink to a versioned pair, compares decision and charge probes and restores the earlier pointer in a finally block. On drift, harm or billing failure keep dispatch stopped and replay the retained pair. No production installer belongs to this exercise. See [promotion](promotion.md).
