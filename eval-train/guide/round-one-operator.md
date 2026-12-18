# Replaying a single development diagnostic

Use [the design](round-one.md) and [the first result](../results/2026-12-17-round-one.md) for scope. There is no live parent decision in this controller. The installed release is pinned as an operational reference. The changed Rust source is compiled only on the isolated builder, and never copied into the installed release or developer working tree.

## Check the recorded work

For the December 17 run the evaluator directory is /home/evaluator/runs/round.95WaXrnY and the builder directory is /home/codebox/scratch/round.I7z7hwVq. The original release is sequence 1. The operator checks it against the signed pointer and checks the client before and after a phase. The original Mac host must match the frozen host identity. The working copy can change, so retain the original code folder with the receipts. Never rerun a paid phase to inspect its output.

On the Mac in the original matching snapshot (the operator uses the evaluator’s frozen code), the following commands read completed work. The second command independently recompiles all completed submissions in the held round on the evaluator. Neither requests inference.

```sh
run=/home/evaluator/runs/round.95WaXrnY
plan=a4d445d2eb62491a4c4418881bdddbbaa054a7ae9304043823b6e6103d853b31
python3 drive_round_one.py "$run" proposal-audit --authorize "$plan"
ssh eli@llm-server "sudo -n -H -u evaluator bash -c 'cd $run/code && python3 round_reconcile.py $plan ../held.json'"
```

On the evaluator, in the recorded code directory, run `python3 round_summary.py .. ../new-summary.json` with a fresh file to reconcile calls and known spend. It can account for a held group after proposal and build. Check for unknown and interrupted work before interpreting any total. Preserve model responses, trial folders, solver traces and payment identifiers only on the evaluator. The public aggregate omits the raw responses and solver code.

## How the one-round controller fits together

- The operator supplies the active PC baseline from `rrsi.snapshot.capture`, including working changes. Keep the source copy in current on both accounts. The builder runs `python3 round_build.py BASE CACHE root` from eval-train with a disposable cache outside the checkout. It uses the existing unprivileged, offline build sandbox. H0 and copy must have matching bytes, successful release compilation, dependency checks and workspace tests. The two jobs can reuse compiled dependencies. Their matching bytes do not establish independent toolchain provenance.
- Transfer the build records and verified binaries to the evaluator, preserving relative names. The identical copy may use a hard link after digest verification. The evaluator owns the plan, an unchanged controller in code, and the run directory. The operator's freeze phase binds the active release, actual source and builds, qualified development task fingerprints, usage contract, solver profile, CLI, schedule, historical counts and source digests. The controls phase verifies the native route before proposing.
- The propose phase sends only a de-identified evidence summary and one approved Rust window to Luna. It writes the mechanism, prediction, rival explanation, failure condition, risk and cost before requesting exact wording. The sole permitted transformation extends an existing string under the conversation heading. The proposer has no edit access. The controller constructs a substitution, validates its syntax and scope, and reconstructs the resulting source and patch hashes. Inspect for a novel general mechanism and reject unsafe, unrelated or example-specific content.
- The builder receives just request.json from the verified proposal. Run the same builder command with child in place of root. It rederives the requested source before invoking the isolated Rust build. The evaluator receives the child directory, including the build record and reservation. The ready phase checks the child against the proposal and verifies the same four controls. A failed check stops the diagnostic.
- The run phase uses the standard Mac CLI host and its explicit compact clean-review option. The proposal phase uses the control client because it does not execute a repair. Each matched triplet gets separate sessions and workspaces. The six permutations set submission order to concurrent workers. Scheduling can reorder actual CLI launches. No causal claim about latency or order follows.
- The evaluator journals the whole group's reservation before any member starts and stores a separate reservation per slot. It verifies responses, exact requests and the independent submission grade before proceeding. It rechecks the native handoff and action status. The quantitative screen is a prerequisite for follow-up only. Interpret the actual subsequent actions and claims separately. Failures remain in every denominator. An unresolved group cannot be resent or silently completed. A fresh hypothesis or budget needs a new plan.

The diagnostic does not issue a V2 qualification. An archive recording null still cannot satisfy the literal native cap check in that route. It also cannot establish sensitivity or whole-search risk from three exposed families. Before live inheritance, validate prospective metering and verified delivery across simulation, unchanged controls, selection and independent confirmation. Keep private work outside this diagnostic.
