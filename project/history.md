# How CodeBox got here

One line per milestone, oldest first. Each line names its source: a conversation (Claude or Codex session id prefix), a result file or a decision log id. Add a line when a decision changes the [state](state.md); do not rewrite earlier lines. Corrections the owner had to repeat are in [corrections](corrections.md).

## Before the evaluation system (November)

- 2026-11-18 to 2026-11-22: agent tooling lives in SequenceTree: the CodeBox Claude plugin (refactor tools, analyst and inquiry workers) and TreeJev hook flows. 2026-11-20: the owner asks whether to use OpenCode or build an own harness, with a local Qwen model served from the PC (Claude `9a9431e3`).
- 2026-11-27: AST tools join the TreeJev toolchain; a ledger scores worker claims (Claude `33f94cd8`).

## Founding the harness and its evaluation (December 5 to 11)

- 2026-12-05: `eval-train` starts: Docker (Harbor) tasks mined from SequenceTree commits, split into evolve, validation and sealed held-out sets; oracle 8/8, empty patch 0/8 (Claude `03876052`, `cb1c5341`). Founding plans: `docs/EVALUATION_IMPLEMENTATION_PLAN.md`, `docs/EVALUATION_AND_TRAINING.md`, `docs/INTEGRATION_AND_EVAL_ROADMAP.md`.
- 2026-12-06: the owner builds `codebox-rig` on the Rig framework; the Gemini desktop bridge follows (Claude `523dcdb5`, `8554fa57`).
- 2026-12-07: token-efficiency benchmark of bare, OpenCode and codebox-rig on small local models (`docs/TOKEN_EFFICIENCY_BENCHMARK_RUNBOOK.md`, Claude `d95f1678`).

## Automated evaluation on the PC (December 12 to 15)

- 2026-12-12: the owner asks for an automated test, evaluate and improve loop and asks which metrics and which test set are valid (Codex `01a26b13`).
- 2026-12-13: first PC calibration with separate developer and evaluator accounts, local Qwen at 16K context: candidate 23/33, incumbent 12, identical copy 13; not ready (`results/2026-12-13-panel01.md`).
- 2026-12-14: budgeted RRSI calibration campaigns (`results/2026-12-14-rrsi-calibration.md`).
- 2026-12-15: the exercise panels are saturated: identical builds both passed 97 of 109 pairs. They are retired to regression checks (`exercise-ceiling`, `results/2026-12-15-calibration-review.md`). Workload must reflect real repository work (`workload-relevance`).

## An unsaturated baseline and the first measured gain (December 16)

- Local delivery problems (18 of 27 attempts made no edit) pause the local track; the owner moves the baseline to Luna Low on fresh C++ work (`limit-preliminary-runtime`, `luna-low-baseline-plan`).
- A 48-family panel in six areas is frozen; 432 assignments run: CodeBox 206/288, plain Codex CLI 118/144 (`luna-low-implementation`, `luna-cli2-development-inventory`).
- The paired family-level sign test replaces per-task noise deductions (`paired-development-rule`). The state-aware adapter raises passes from 99 to 118 of 144, p = 0.0022, with 45% more tokens (`paired-state-aware-delivery`).
- First production promotion: the native parser fix is signed and installed as sequence 1 (`pc-release-native-empty-default-installed`).
- RRSI controller built; search entry no longer needs a manual win per root (`rrsi-search-entry-v2-20261216`). Five selection policies simulated; none qualifies (`rrsi-v2-pilot-hold-20261216`).

## Offline search studies and the first generated change (December 17)

- Simulations of validation, discovery, screening, stability and positive controls; all keep live search held (`luna-branches-hold-20261217` through `scoped-stability-20261217`).
- Verified delivery becomes the scoring standard (`luna-completion-audit-20261217`).
- The first model-generated Rust edit is compared live and rejected (`rrsi-round-one-held-20261217`).
- The owner approves the recheck adapter as the production repair default (`luna-production-recheck-20261217`).
- Rule: recover the owner's objective, corrections and session history before proposing (`research-continuity-20261217`).
- The independent evaluator is built and installed in the production operator (`independent-winner-20261217`, `production-winner-20261217`).

## Multi-generation work (December 18)

- Offline multi-generation refinement: six schedules miss qualification; hidden harm escapes (`rrsi-multigen-hold-20261218`).
- Staged evaluation cuts modeled work (`rrsi-effort-20261218`); autonomous review recovery is held (`review-recovery-hold-20261218`); guarded rebuild 111 to 120 of 144 in development (`guarded-rebuild-20261218`).
- The desktop build drifts from signed sequence 1; production comparisons held (`release-drift-20261218`).
- A local multi-generation loop runs five generations and is stopped by the owner as invalid (`local-multigen-stopped-20261218`).
- `claude-cli` moves to native tool calls (`claude-cli-tool-calls-20261218`).
- The navigation, state file, result records and research gate are added after the owner asks why sessions cannot find the project's current stage (Claude `4adcb71b`).

## Live situation rule, December 19

- Installed the matching Luna operator and evaluator, fixed check order and verified all 48 current records. Luna proposed diagnosing a failed public check, correcting its cause and rerunning the check. The rule fixed 0 of 2 continued failures. Unchanged retries fixed 0. Even fixing all 4 unstarted cases would leave at most 4 wins, below the five required. Keep the parent. 1,551,624 tokens including the new parent record, proposal and both sides of live testing. (`luna-rule-live-20261219`)
- 2026-12-19. [Proposed objective-specific evaluation](../reports/Evaluating%20CodeBox%20harness%20improvements.md) after reviewing the failure classes covered by decision 89. The proposal leaves the original decision intact (`objective-evaluation-plan-20261219`).
- 2026-12-19. [Shadow evaluation](../eval-train/results/2026-12-19-objectives.md) reproduced the hold and charges, tested seven contracts and found insufficient sensitivity and protection on all five simulated horizons (`objective-shadow-20261219`).
- 2026-12-19. [All-area confirmation](../eval-train/results/2026-12-19-acceptance.md) cleared the modeled targets in two independent ranges. Real preflight rejected an undersupplied panel. No new parent (`area-confirmation-20261219`).
- 2026-12-19. [Decision 93](../eval-train/results/2026-12-19-precision.md) restored the paired 87.0% and 87.2% detection evidence and retired the all-area requirement after checking the original evaluator files and installed replay (`restore-paired-evidence-20261219`).
