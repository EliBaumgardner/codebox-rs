# Spending less on rejected proposals and checking visible C++ behavior

December 18, 2026. Development only. Start with [current decisions](decisions.md) and the [study report](../results/2026-12-18-effort.md). The installed operator, H0 and live authorization are unchanged.

## Staged comparisons

Use the existing isolated setup in the [multigeneration guide](multigen.md). In the active PC evaluation source, the additional switch is available on the offline operator.

```sh
python3 -B run_eval.py rrsi refine --help
python3 -B run_eval.py rrsi refine "$P" "$I" guide/multigen-replicate.json "$NEW_OUT" --staged --jobs 6
```

A new output is required when the switch or sources change. The journal binds the flag and fingerprints. The strict paired comparator stays intact. Other lanes first evaluate common and protected work. A hard failure or floor failure ends the comparison. Next, compare the current parent and candidate. Stop on an efficiency veto or if neither promotion nor the single follow-up is possible. Preserve a positive inconclusive change when it could still earn that follow-up. Request the fresh H0 arm and area recheck for every survivor. Only the full decision can approve a change. Unknown results stay unmeasured. Do not reuse a skipped result or count an unmade call as an observed success.

Matched simulation preserves the original H0 draw position when deferring that arm. Separately priced calls, build costs, invalid receipts and provider timing require independent native checks. The staged rule leaves the existing hard ceiling intact and does not authorize live scheduling. The simulator's proposals do not consume detailed prior feedback. Reconcile the effect of shorter rejection histories on future proposals before any real adoption.

## Isolated review of a saved C++ edit

The development entry point is `luna.cli_study.trial` with an explicitly isolated state-aware plan, `scope="offline public review"`, `public_review=True` and an exposed evolve task. It refuses the recursive transport, plain CLI and checkpoint combinations. Leave the option unset for the ordinary treatment. The optional `contract_review` record contains the digest of the initial public files, one public C++ example and an ordered list of short expectation labels. Return 40 plus the zero-based label index for a mismatch. Freeze the record before reading the candidate. The repository includes six exposed fixtures for wiring and regression checks only. Do not use these to select a new parent.

After a saved edit and a recognizable successful public shell exchange, one existing follow-up request may receive an advisory if time remains. The extra example runs in a temporary copy in the pinned offline image. It cannot change the submission, replace the public check or count as a final verdict. The worker receives a fixed expectation label on a mismatch. A passing probe sends no positive certification. Unavailable checks and timeouts are recorded separately. Inspect `public-review.json` and the retained request. The hook schedules no separate model request. Later corrective turns could still cost tokens and must be charged.

Without a contract example the research option reports changed executable lines missed by a fresh instrumented public run. The broad coverage signal was too nonspecific for forced retry. Ignore it as a classifier. Restrict these probes to the flat C++20 panel format, prequalified public sources and ordinary project files. No hidden task, test or solution is supplied to the reviewer.

## Reproduction

Run on a reviewed isolated copy on the evaluator under the same development-only permissions. The public check scripts require the pinned image, the original exposed trials, and no model credentials. Use new output paths. The old closed trials are read-only inputs. Relative paths start in `eval-train/`.

```sh
ARCHIVE=/home/evaluator/runs/luna-paired.bNyMYdB6/study
CONTROL=results/multigen-study/positive-original
FIXTURES=tests/fixtures/public_review
DURATION=/home/evaluator/runs/multigen.m1BFDuAa/duration
SPEC=guide/multigen-replicate.json
python3 -B multigen_cost.py "$DURATION" "$SPEC" results/multigen-study/duration/plan.json "$COST_OUT"
python3 -B staged_replay.py "$P" "$I" "$SPEC" "$DURATION" "$REPLAY_OUT"
python3 -B protection_reserve.py "$DURATION" "$SPEC" "$RESERVE_OUT"
python3 -B public_review_audit.py "$ARCHIVE" "$CONTROL" "$COVERAGE_OUT"
python3 -B contract_review_audit.py "$ARCHIVE" "$CONTROL" "$FIXTURES" "$BEHAVIOR_OUT"
python3 -B public_review_smoke.py "$ARCHIVE" "$FIXTURES" "$NATIVE_OUT"
```

For public API repairs, `public_compat.plan_for_task(plan, task)` returns an opt-in development plan and reason, or no plan when unsupported. It requires one recognizable struct in an editable header and visible brace construction in the public example. The compiler establishes the old construction forms before an edit. Prequalify against a reference and alternative before using this check beyond the exposed diagnostic. Keep extra compilation costs in the ledger. The broad `--all-aggregates` mode is for reproducing the failed classifier only.

```sh
python3 -B compat_audit.py "$ARCHIVE" "$CONTROL" "$CALLER_OUT"
```

No automatic learning or model improvement may be inferred from the smoke test. It deliberately substitutes another archived edit after the warning. Review new mechanisms against paired unchanged copies, with the same review opportunity, cost and unseen families. Retain the original public check, independent grade, honest delivery requirements and signed release controls.
