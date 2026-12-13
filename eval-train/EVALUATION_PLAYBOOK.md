# How to investigate a C++ harness change

Use this guide when another agent asks whether the harness solves more real work, preserves working tasks or uses fewer tokens. The [evaluation protocol](../docs/EVALUATION_METHODOLOGY.md) defines the decision rules. The [project procedures](../AGENT_PROCEDURES.md) define how to investigate and change this repository.

## Start with the user's decision

State what the user could safely do if the result was positive. Then write down one observation that would make you recommend keeping the incumbent. Do this before reading scores.

For example, a shorter directory listing is useful only if the agent still finds the relevant files. A production change also needs successful builds and tests, no lost tasks and no increase in total provider tokens. A single successful replay can demonstrate a mechanism. A release claim requires independent evidence.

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
Independent checks, evidence owner and private confirmation plan
What would change the recommendation
```

Write the most plausible competing explanation beside your hypothesis. For example, a token reduction could come from finding code faster, losing tools through chat routing, or terminating without an edit. Pick a check that distinguishes those possibilities.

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

## Build the panel and challenge the grader

Sample from the user's actual mix of builds, debugging, API changes, refactors, concurrency, performance and multi-turn work. Include easy anchors, typical jobs, difficult jobs and previously solved tasks. Report gaps in that mix. A balanced diagnostic set does not estimate the user's overall success rate without workload weights.

- Group related commits, near-duplicate prompts, one repository's closely related subsystems and every turn of an episode before splitting. Keep a family in one partition. Manually review semantic overlap beyond the loader's exact file checks.
- Use `evolve` for diagnosis and proposal feedback. Use `retention` for predeclared protections with documented successes. A retention label alone proves nothing. Use `val` for selection. Store fresh `heldout` cases outside the checkout, synced directories and automated proposer's account. Retire revealed confirmation data.
- For a real session, record the clean start revision, prompt, allowed paths, original successful patch, environment, independent tests and provenance. Verify the fix from the original starting state. Curate an independent task before a future campaign. Never relabel a validation success to fill an empty retention set.
- Run the unmodified workspace, reference fix, a different correct implementation and at least one realistic broken implementation. Check deletions, forbidden edits and missing tests. An unchanged tree must fail, valid alternatives must pass and the broken version must fail for the intended reason. Inspect compiler output. A missing build dependency is an infrastructure problem.
- Test boundaries explicitly. Include zero, overflow and aliasing for data transforms, two translation units for header linkage, shared state under concurrent callers and earlier behavior after a follow-up. A passing thread stress test cannot prove race freedom. Counting calls to one allocator covers only the observed path.
- For large projects, use the repository's independent build and regression suite. Do not extrapolate a single header repair to a repository-scale feature.

## Collect a baseline before proposing changes

Run from `eval-train/` in the evaluator checkout. Use a Linux harness binary compatible with the local worker image, Docker and Python 3.12 or later. The example requires a dedicated local Ollama server with the named model installed. Verify the binary path and image first. The example selects four public tasks, three attempts each and normal routing.

```bash
docker image inspect codebox-eval-worker:local --format '{{.Id}}'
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

The baseline command accepts one isolated arm, zero retries and development or retention tasks. Use separate plans for single prompts and sessions. For a controlled coding diagnostic, set the arm's `profile` to the absolute path of [coding.toml](turn_profiles/coding.toml) and use a fresh output directory. Preserve the ordinary-routing results. A profile that forces code mode changes what you measured.

To resume, repeat only the final command with the same inputs. Never delete failed rows to obtain a better score. If the runner reports incomplete evidence, inspect the individual records. A successful process exit means the baseline finished with complete evidence. It does not indicate a useful model.

## When inference runs on the desktop

Run `llmServer status` before scheduling work. Check the active model revision and reported context with the server operator. A service alias such as `coder` can change. Check one short streaming request for a final usage record before counting any trials. A service being reachable does not establish that it accepts the tool schema. Record the server build, model hash, template, worker image and hardware where available.

Use the provider's authorized client for authentication. The example above assumes an unauthenticated loopback endpoint. For the desktop, an evaluator-side transport must authenticate only the intended inference endpoint. Keep credentials out of plans, prompts, repository files, trial logs and solver environments. Do not send reference solutions, hidden checks, private holdouts or unrelated project material to the model.

Keep inference and verification separate. If the same frozen binary cannot run on a different CPU architecture, leave the solver and grader on their original host and change only the inference endpoint. Record where each part ran. Separate results when hardware, model variant, tool routing or budget changes. A desktop with a longer deadline cannot establish a speedup over a smaller local model.

Check free disk space on both ends before downloading a model. Leave headroom for swap, builds, Docker and trial snapshots. Store new files in a dedicated directory. When relocating them, verify the destination against a source checksum manifest before removing the temporary local copy. Log interrupted writes as incomplete. Resume with the saved reservation and keep the original usage ledger.

## Read the evidence in order

1. Check `plan.json`, `controls/` and the exact number of reserved and completed trials. Check model identity, prompts, worker, tool permissions and budgets. Explain every exclusion.
2. In `trials/<task>.<repeat>.baseline/0/`, read `trace.jsonl`, `submission/`, `verifier.log`, `usage.jsonl` and `result.json` together. Verify actual edits and checkpoint snapshots. Inspect one apparent win, one loss and the highest-cost case. If a case is missing, say so.
3. Read `baseline.json`. Report verified successes divided by all scheduled attempts, each task's successes out of the same repeat count, and how many tasks passed every repeat. For incomplete runs, report verified counts and missing outcomes separately. Keep observed partial tokens as a lower bound. The runner withholds tokens per success if evidence is incomplete or no task passed.
4. Check `positives.json`. It indexes independently regraded passing retention attempts. Require repeated success before describing a task as stable. Three successes out of three are a pilot observation, not a guarantee. Count distinct families when reasoning about generalization.
5. Compare traces to the actual failure. If the agent gave a good answer but made no edit, the coding case failed. If it produced the correct fix and the grader rejected it, quarantine the fixture and rerun every affected arm after repair. If the agent timed out, count the failure under that budget and preserve any unknown usage.

**Cost example.** The December 12 small-model ordinary-routing run produced one correct ticket fix in twelve attempts. The passing attempt used 10,722 tokens. The panel consumed 59,213 tokens, so cost per verified success was 59,213. The ticket task passed once in three tries. No task passed all three. Treating the successful trace as a complete baseline would hide both the failures and most of the cost.

**Grader example.** A desktop run fixed the numeric behavior of a header in all three attempts but removed `inline` each time. A second source file exposed duplicate definitions in all three. A separate mixed-input test rejected the evaluator's own peak solution because infinity won over finite values. Preserve both counterexamples. Verify that the old solution fails for the predicted reason and a different correct implementation passes. Keep the original ledger, record a separate replay, and start a fresh campaign for any decision. See the [experiment record](../ongoing-issues/cpp-evaluator-at-floor.md).

## Decide whether to search

First check that the grader can separate a useful candidate from a no-op, an expensive gain, a cheaper failure and a gain hiding one protected loss. Then measure a manual candidate and an identical copy of the incumbent on the same frozen inputs. Use the [calibration command and exact decision rules](../docs/EVALUATION_METHODOLOGY.md#calibration-before-search). Repeated successes and failures provide the signal needed for a comparison. A panel at the floor or ceiling cannot demonstrate useful discrimination on quality.

Check whether the decision is even possible. For the current one-sided sign screen at 0.05, four independent wins with no losses have tail probability 1/16. Five have 1/32. If only three development families have any room to improve, even perfect improvements on those three cannot clear the screen. More repeats of those families measure reliability. They do not add independent families. Before a new experiment, sample more distinct tasks of appropriate difficulty from the intended workload. Keep the previous cases and do not lower the threshold in response to scores.

A successful baseline never authorizes automated search by itself. Only the independent controller may score, select and recommend review. Keep the proposer away from hidden checks, reference patches, retention feedback and selection outcomes. Preserve all attempted changes and costs. An observed per-task loss blocks selection even when the average improves.

For a paired comparison, report family-weighted first-attempt success, all-repeat success, every lost task, provider input plus output tokens across all attempts, cost per success and uncertainty. Distinguish an observed tie from supported non-regression. Keep the incumbent when evidence is insufficient.

## Hand off a reproducible decision

Write what changed in behavior, whether that helps the user, and what follows. Include the frozen plan and evaluator hashes, raw evidence location, exact commands, provider settings, failed controls, per-task results, any departures from the original plan and what the run cannot show. Identify the next experiment that could change your conclusion. Keep private artifacts and credentials out of the repository.
