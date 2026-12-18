# Glossary

Terms the guide, decision log and results use without explaining them.

## The improvement loop

- **RRSI.** Recursive self-improvement: a model proposes changes to the harness, the evaluator accepts real improvements, and accepted changes are inherited by the next round. The project's version is described in `guide/rrsi.md`; it is not a replication of the Google paper (arXiv 2609.24972).
- **H0.** The frozen starting harness. Every search is judged against it at the end.
- **Generation (round).** One proposal and its evaluation.
- **Parent.** The version the next proposal edits. In the recursive lane an accepted change becomes the parent; in the fixed-base lane every proposal edits H0.
- **Descendant (child).** A version built from a parent by one proposal.
- **Recursive lane, fixed-base lane.** Two searches with equal budgets, one inheriting accepted changes and one always editing H0. Recursion is shown only if the recursive lane beats the fixed-base lane.
- **Provisional (temporary) step.** A change allowed to seed one more proposal before it is confirmed. It earns no ancestry credit.
- **Confirmed first parent.** The first change accepted as a parent under the full rule. None exists yet.
- **Incumbent.** The current accepted harness that a candidate must beat.
- **Live search, live hold.** Live search means proposals tested by real model runs. "Held" means it is not authorized; only offline simulation runs.

## Measurement

- **Family.** A group of tasks that need the same kind of work; the unit of comparison, so many similar tasks cannot outvote one hard area.
- **Area.** One of six kinds of work, eight families each: real-time audio, cross-thread communication, plugin state, desktop UI, API and data model, clang and builds (`guide/luna-work.md`). Losses are checked per area.
- **Luna Low.** The solver model and effort used for the main panel. The panel is 48 C++ families, three attempts each per arm (144 attempts).
- **Arm.** One harness configuration in a comparison: for example the incumbent, the candidate, an identical copy or plain Codex CLI.
- **Identical copy (A2, unchanged control).** A second run of the unchanged harness. The difference between it and the first run is the noise a real gain must exceed.
- **Paired comparison (paired control, paired rule).** Candidate and incumbent run on the same families; a sign randomization test decides whether the candidate wins more families than chance allows (`paired-development-rule`).
- **First look.** The first planned point at which the paired test may stop early.
- **Saturated.** A workload where every arm already passes almost everything, so no gain can show. The two exercise sets are saturated and used only for regression checks.
- **Exposed.** A task whose answer the proposer or developer has seen; it can show a mechanism but not a gain.
- **Verified delivery.** An edit was written to the authorized source and passes the supplementary checks, not only the public example.
- **Missing edit, wrong edit.** No source change was submitted, or one was submitted and failed. Counted separately.
- **Protected checks, retention.** Tasks the harness already passes that a candidate must not break.
- **Recheck (evaluator).** A second comparison on separate families, run on the weakest area before acceptance.
- **Recheck profile.** The production Luna repair profile the owner approved on 2026-12-17: the state-aware adapter plus the header linkage safeguard, a brief reviewer after a clean first edit and a shorter reviewer after a single-file correction. `CODEBOX_LUNA_REPAIR_PROFILE=control` restores the prior behavior (`guide/luna-production.md`).
- **Simulation.** A replay that resamples recorded outcomes from the 45 complete families to estimate how often a rule accepts gains or harm. No model is called.

## Production

- **Signed release, sequence 1.** The production build, signed by the evaluator account and installed on the PC on 2026-12-16 (native parser fix). Digest a401d918.
- **Release drift.** The running desktop launcher differs from the signed release; production comparisons wait until it is rechecked.
- **State-aware adapter.** The Luna CLI adapter that tells an untouched workspace from one with saved changes, supplies current paths and file contents, and asks for typed operations before summary text (`guide/paired-screen.md`). First measured gain: 99 to 118 of 144.
- **Guarded rebuild.** An opt-in development route that rebuilds a failing component under extra checks.
- **Evaluator account.** A separate PC account that holds baselines and grades; the developer account cannot read it.
- **PC, Mac.** The active checkout is `codebox@llm-server:~/src/codebox-rs`; the Mac checkout is a recovery copy.
