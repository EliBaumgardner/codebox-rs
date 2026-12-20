# Objective-specific evaluation

The development scorer separates eligibility, activation, behavior, delivery, preservation, evidence quality and cost. Its findings support scoped review. It cannot replace the parent or install a release. Read [the seven contracts](../../docs/EVALUATION_METHODOLOGY.md#match-the-test-to-the-change).

## Read the decision 89 comparison

On the Mac use the staged operator, whose controller path is relative to its own installation. Supply the configured evaluator operator SSH destination in `HOST`. The archive path below belongs to the evaluator. Do not grant the developer access to its contents.

```sh
cd "$HOME/.local/share/codebox-luna/acceptance-dhX1geui"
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

The [scripted route checks](../rrsi/route_checks.py) run the built harness with temporary projects and local stand-ins. On Linux, run `python3 -B -m rrsi.route_checks ../target/debug/codebox-rig` from eval-train. The [saved evidence](../results/2026-12-19-acceptance/routes.jsonl) covers reads, missing files, allowed and denied writes, path aliases and malformed operations. The independent disk observer detects transient writes.

| Route | What is verified | Limit |
|---|---|---|
| Luna via CLI | Archived work orders, tool traces, usage, handoff and scripted file controls | No provider seed. Worker logs alone cannot certify the logger. |
| Local compatible HTTP | Call meter, scripted streaming, replay, seeded divergence and files | Require complete usage fields. A custom base URL routes to the compatible backend. |
| Claude CLI | Native tool protocol, resume and scripted file controls | No live matched objective measurement. |
| Gemini CLI, Antigravity and desktop bridge | Local doubles and file effects | Live pairing, billing and seeds unverified. |
| Anthropic and Gemini APIs | Local HTTP controls and request construction | Native OpenAI requests have separate Rust tests. Provider billing and actual cache benefits remain unmeasured. |

Use [callrecord.py](../callrecord.py) to reconcile charges. Missing capabilities remain unknown. A successful fixture does not extend one route's live evidence to another.

## Staging

The isolated operator points to `/home/evaluator/runs/acceptance.dhX1geui/controller`. [bench_pair.py](../rrsi/bench_pair.py) checks file identity and rehearses recovery using a disposable pointer. On drift, damage or unknown charges stop dispatch and verify the retained pair. See [promotion](promotion.md).
