# Working on CodeBox

**Start here: [project/README.md](project/README.md).** It says where the project is now, how it got there, what is planned and what the latest test data shows, and links each source document.

## Research before deciding

First understand the owner's actual question, objective and corrections. A correction changes how to pursue the outstanding request. Do not infer either a new task or a request to stop. Before giving a substantive answer, forming a hypothesis, recommending a direction or acting on one, reconstruct what is already known.

Read the relevant prior conversations, including the owner's words and follow-ups, alongside the project knowledge base, decisions, original results and current implementation. Follow references across sessions and check what has been superseded. Investigate the question independently through original papers, relevant books and handbooks, current online sources, implementations and contrary evidence. Look beyond the existing bibliography. Explain how the sources fit together, where they disagree and which facts change the decision. A recap or a list of citations alone is insufficient.

Read the whole record, not a sample. In a session about evaluation or the project's direction, the record is every earlier Claude Code and Codex conversation about the harness, in date order from the first, and every procedure, guide, result and issue document. `python3 scripts/research-coverage.py status <session-id>` lists it with what this session has read. Do not decide on your own that you know enough. Until the whole record is read, an answer starts with its coverage line, names what is unread and what that leaves unknown, and proposes nothing. On the Mac, the TreeJev Stop step `codebox-research-gate` holds any answer that breaks this rule.

Keep established gains, their conditions and remaining limits together. Name missing evidence and the conclusions it prevents. If a correction invalidates a conclusion, carry the correction into the next decision. Preserve authorized work unless the owner changes its scope.

For evaluation and promotion, run `python3 -B scripts/evaluation-context.py --check` without an ID. Review the [current overview](eval-train/guide/evaluation-context.md), all new and parallel decisions, session corrections, study-specific definitions, and actual deployed state. Resolve any alerts before using a measurement as current. An ID requests historical ancestry only. Keep a new decision and its evidence in the log with the affected topics and session. In the same session add a [result record](eval-train/results/RECORD_SCHEMA.md), rewrite [project/state.md](project/state.md) and run `python3 scripts/results.py --check`; it fails until the state names the newest decision. Re-run the context check before reporting.

## Project guidance

**Keep the harness model-agnostic (owner, 2026-12-19).** The harness and its evaluation must work with any model the owner runs: the local coder, Luna, Claude or another provider. Keep provider-specific behavior behind the provider interface. Record and replay every model call in one format whatever the route. Express cost in each provider's own units (fresh input, cached input, output, wall time) instead of assuming one. A method or tool that works for only one model is incomplete until it covers the others or states why it cannot. A provider capability such as a sampling seed may be used where it exists, with a fallback where it does not.

Before settling a hypothesis or running tests, investigate the actual failure and the strongest competing explanations. Read relevant original research, new work outside the existing bibliography, implementations and contrary results. Apply each method to the current evidence and say what would disprove it. Reusing prior decisions is necessary for continuity. It cannot substitute for this investigation or justify an assumption after scoring. See the [evaluation research procedure](eval-train/EVALUATION_PLAYBOOK.md#before-forming-a-hypothesis).

Before evaluation work, read [state](project/state.md), [latest results](project/latest-results.md) and the [current decisions](eval-train/guide/decisions.md), then the newer entries in [the decision log](eval-train/evaluation_decisions.json), if any. Resolve conflicts by scope and explicit supersession, then verify the running code. A newer design can precede its implementation. Reuse valid evaluator evidence and refresh only affected checks. A manual win per root is no longer required.

CodeBox serves C++ engineers working in existing repositories. Start from the concrete work and explain your engineering judgment. Use measurement to challenge that judgment.

Read [project procedures](AGENT_PROCEDURES.md) for the part you are working on. For a recurring problem, recover the prior decision and its reason before reopening it. The two saturated exercise sets are for regression checks.

For harness promotion, read the [release history](eval-train/results/README.md), [pilot report](eval-train/results/2026-12-16-promotion.md) and [five-stage procedure](eval-train/guide/promotion.md). Verify the live release and the PC decision log before resuming. A review packet alone does not establish deployment.

On a correction or recurring failure, check the prior decision before rerunning or finishing. If the principle was wrong, revise it. If it was missed, fix where it should have guided the work. For evaluations, record the evidence and what would change the decision in the guide and PC log. Report what changed.

## Machines

The active checkout is `codebox@llm-server:~/src/codebox-rs`; record decisions and results there. The Mac checkout (`~/Documents/GitHub/codebox-rs`) is a recovery copy whose `AGENTS.md`, `project/` and evaluation documents are copied from the PC. Check the PC's current status before treating any candidate as deployed.
