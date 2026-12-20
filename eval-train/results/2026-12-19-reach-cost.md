# Cutting the token cost of testing a candidate rule

December 19, 2026, `reach-cost-20261219`. Follows [the rule proposer](2026-12-19-rule-proposer.md) (`rule-proposer-20261219`). **The proposer now sees what testing each situation costs. `reach.py continue --sequential` stops as soon as the decision is certain, which adds no error, and can sample the passes, which adds a bounded error. Caching and fixed input are measured per provider route but not changed, because changing them stops the stored runs from replaying. Nothing readable without a model call narrows the clean-pass situation.** No model was called; request sizes were captured with a local server standing in for the provider. H0, the live hold and the installed evaluator are unchanged.

Data: [reach-cost-20261219](reach-cost-20261219/). Stored record: the December 16 Luna Low adapter record (286 runs, `bank-free.json` of `/home/evaluator/runs/reach.Zu3ilBJx`).

## Terms

- **Reach** of a situation rule: the stored runs that entered the situation with another request still to come. Only those runs can change, so only those are continued on the model.
- **Continue**: replay a stored run unchanged up to the rule's first changed request, then run the rest on the model and grade it with the hidden tests.
- **Need**: the net gain (wins minus losses) the decision rule requires, 6 of 286 at `--gain 2.0`, with a one-sided sign test at alpha 0.05, at most 2 net losses in any area and none in a family the parent always passed (a protected pass).
- **AUC**: the chance that a randomly chosen failure scores above a randomly chosen pass; 0.5 is no separation.

## 1. The proposer sees each situation's price

`rrsi.rules.price` gives, per situation, the tokens to continue every reached run and the cheapest valid test: every stored failure and protected pass, plus the fewest other passes with which a clean result could still be accepted. The per-run price is the stored later tokens after the situation, floored at the median call. `rule_generation.py propose --ceiling N` shows the prices and refuses a rule whose cheapest valid test is above the ceiling or cannot accept.

| Situation | Runs reached | All reached (tokens) | Cheapest valid test (tokens) |
|---|---|---|---|
| `tools_no_edit` | 3 | 206,267 | none can accept |
| `edit_unchecked` | 3 | 59,409 | none can accept |
| `edit_public_fail` | 23 | 1,096,898 | 992,946 |
| `edit_public_pass_finding` | 71 | 2,942,939 | 2,135,843 |
| `edit_public_pass_clean` | 238 | 4,073,158 | 2,177,667 |

## 2. Staged test: exact stopping and sampled passes

**The defect fixed.** The old `--early-accept` (an e-value test) could accept on wins alone, because failures run first and the passes that could still break had not run. It now accepts only when every reached pass has settled, since the remaining failures can only add wins (`reach_noise.settled_advance`).

**The staged test** (`--sample-passes`):

1. Stage 1 continues every stored failure and every protected pass, and stops as soon as no outcome of the rest can change the decision (exact).
2. From the result, it picks n, the fewest other passes for which the rule would still advance if none of them broke.
3. It continues the head of a random order of those passes. At the n-th it bounds the losses among the unrun passes from above (exact hypergeometric, alpha/2) and applies the sign test at alpha/2 with that bound counted as losses.
4. Any break in the sample means it continues the same order to the end, which carries no sampling error. Holds are always exact.

Error from sampling therefore sits only in an advance, and is bounded by alpha. Protected passes stay enumerated unless `--sample-protected` is given. That flag weakens the zero-loss guard, so using it is the owner's decision.

**Simulation** (`reach_sim.py --reach entered --per-kind 2000 --truths measured`; true effects drawn from the stored outcomes and the December 18 same-state control). Clean-pass situation, acceptance rate and mean tokens:

| True effect (net points) | All reached runs | Exact stopping | Staged sample |
|---|---|---|---|
| Useful (+6.22) | 1.000, 4.81M | 1.000, 4.81M | 1.000, 3.41M (165 runs) |
| Weak (+2.34) | 0.637, 4.64M | 0.636, 3.27M | 0.653, 3.16M |
| Some harm (+2.87) | 0.019 | 0.015 | 0.022 |
| One area loses 5 points (+4.71) | 0.184, 4.83M | 0.171, 2.29M | 0.209, 2.13M |
| No change or harmful | 0, 4.5 to 4.8M | 0, 0.72M | 0, 0.72M |

- Exact stopping cuts 84% of the cost of a rule with no effect (4.54M to 0.72M) and changes no decision beyond seed noise.
- Sampling cuts 29% of the cost of a useful rule, where exact stopping saves nothing. It adds about 2.5 points to the acceptance of a rule that hides a loss in one area.
- In the other two situations no rule can reach the need, so every rule stops early. Pooling protected passes cuts the useful case to 2.64M but raises the hidden-area-loss acceptance to 0.246. A sampling slack of one break costs more than it saves (3.80M), so the default stays 0.
- **The fixed rule itself accepts the hidden one-area loss 17 to 23% of the time in this situation.** The generation-cost guide's Phase 4 gate quoted "0 to 2.6%". That figure came from the December 18 case, whose useful part gained only 2.10 net points ([study](2026-12-18-reach.md)). The larger the gain, the more easily it carries a hidden area loss past the gain test. The gate is restated as no worse than the fixed rule on the same case.

## 3 and 4. Caching and fixed input, per provider route

Correction, same day: the first version of this section said cache hits depend on parallel traffic. That was inferred from 0 cache hits on lone calls and is withdrawn. The data below contradict it, and the providers' documentation names other causes.

**What the harness sends on each route.** Every route carries the harness's own fixed text: system instructions (1,315 characters) and the tool catalog (1,176 to 2,990 characters), measured on 400 kept requests. Command-line routes add the CLI's own fixed text. Each figure below was captured with the harness's own flags and a local server in place of the provider, so no model was called.

| Route | What the provider receives beyond the harness's text | Fixed characters per call | Caching as the harness calls it |
|---|---|---|---|
| `codex-cli` (production Rust backend) | Codex's tools, base instructions, permissions, multi-agent text, the global `AGENTS.md` | 57,145 | OpenAI implicit caching; a new `prompt_cache_key` per process; later steps resume the thread |
| Luna evaluation host (`luna/cli_host.py`, profile `brief`) | The same, with some switches off | 54,758 | Same key behaviour; every call is a new process with the whole transcript in one message |
| The same with the source-draft switches and `include_permissions_instructions=false` | Codex's tools and multi-agent text remain | 26,236 | Same |
| `claude-cli` | A 63-character SDK line and a 1.3k-character environment block (holds the temporary working folder); no tools | About 1,400 | The CLI marks the system text for caching (3 markers); it resumes the session |
| `gemini-cli` | Not measured: the CLI used the stored Google sign-in instead of the capture address | Unknown | Gemini implicit caching; resends the whole history every call |
| API routes through Rig (OpenAI, Anthropic, Gemini, local `llama-server`) | Nothing | 0 | OpenAI and Gemini cache implicitly. Anthropic: Rig sends the cache marker for models whose catalog entry lists the short retention (corrected, see below). The local server's prefix reuse is unchecked |

Correction, later the same day (`prompt-cache-20261219`): this row first said Anthropic caches nothing because the harness sets no cache points. That was read from code, not captured, and it was wrong. A captured request shows Rig 0.47.2 sends the marker for Opus 5.5, Sonnet 5.5 and Sonnet 4.6, but not for Haiku 5.5, whose catalog entry has no retention data. The harness now asks for it on every API route ([prompt caching](2026-12-19-prompt-cache.md)).

**What decides a cache hit, by provider documentation.** OpenAI caching is on by default for prompts of 1,024 tokens or more. A request is routed by a hash of its first tokens (tool definitions included), by its `prompt_cache_key`, and by machine load. It gets cached-input credit only if it reaches a machine still holding that prefix. An unused entry lasts about 5 to 10 minutes, and more than about 15 requests a minute on one key and prefix spill onto other machines ([OpenAI guide](https://developers.openai.com/api/docs/guides/prompt-caching)). Anthropic caches only content marked with `cache_control`, at 512 to 4,096 tokens or more by model, for 5 minutes or 1 hour ([Anthropic](https://platform.claude.com/docs/en/build-with-claude/prompt-caching)). Gemini caches implicitly from 4,096 tokens on current models, best effort ([Gemini](https://aistudio.google.com/docs/caching)). Codex 0.178 sends a new `prompt_cache_key` with every process and sends no `prompt_cache_options`; the two captured calls carried different keys.

**What Luna's calls show.**
- In the stored 432-run study, 12 workers sent 884 calls over 32 minutes. 831 of them (94%) read cached input, nearly all 12,672 tokens, the size of Codex's fixed block. 22 of the 53 misses fell in the first 1.4 minutes. Four calls that came after more than 5 minutes with no traffic still hit.
- Lone calls on December 19 (9 proposal calls, a prefix the study never sent): 1 hit. Rule-proposal calls 2, 3 and 4 ran 8 seconds apart with the same prefix: call 2 missed, call 3 read 12,416 cached tokens, and call 4 missed.
- A miss 8 seconds after a hit on the same prefix is consistent with the documented routing. Each new process carries a new key, so it can land on a machine that does not hold the prefix. The data do not separate the possible causes: this new-key routing, the number of machines already holding the prefix, and load. A test that repeats lone calls with a fixed key against calls with a new key per process would separate them. It costs model tokens.
- The transcript is never cached on the Luna host route, because the host resends it as one new message in a new process. On the Rust `codex-cli` route later steps resume the thread.

**What changing these does to evaluation.** Trimming the fixed text, resuming threads in the host, or fixing a cache key changes either what the model receives or the route it travels. Either way the stored runs no longer replay. The fixed text accounts for most of each call:

- `codex-cli`: 57,145 characters, against a median harness prompt of 7,443 characters;
- `claude-cli`: about 1,400;
- API routes: none.

**Found on the Luna host route:** every evaluation call on the Mac includes the owner's own `~/.codex/AGENTS.md` (1,790 bytes of personal rules), and `--ignore-user-config` does not drop it. The production `codex-cli` capture includes it too. The PC evaluator account has no Codex home. Removing it needs a Codex home for evaluation that holds only the sign-in, which is credential handling and is left to the owner.

## 5. New facts to narrow the clean-pass situation

**The aim.** A rule that acts when a run first passes its public check with no design finding reaches 238 stored runs. 43 of them later failed the hidden tests; 195 passed. Testing a rule there means continuing those runs on the model, and the cost of the test grows with the number of runs reached. A *fact* here is something the harness can read at that moment, from the run or from the task, that is true more often in the runs that will fail. A rule restricted to runs where the fact holds would reach fewer passes per failure, so it could be tested for less.

**How a fact was scored.** For each of the 238 runs, the fact's value was taken at the request that followed the clean pass. The values were read from the parent's kept requests, or computed by running the code at that moment, so no model was called. Each fact was then scored by AUC: the chance that a randomly chosen failing run has a higher value than a randomly chosen passing run. 0.5 means no separation, 1.0 means perfect. Outcomes cluster by task, so every score was computed with the scored task's own runs left out, and every interval resamples whole tasks.

**What was tested and what it gave.**

| Fact | Separation | Notes |
|---|---|---|
| 21 facts of the run: lines added and removed, files changed, edits, checks, failed checks, check output, design findings, stop gates, earlier failures or findings, hedging words and length of the reply, tokens so far, task length | 0.50 to 0.60 each | Every interval includes 0.5. A model combining all 21 scored 0.35 on tasks it had not seen |
| The code at that moment, run five more times, built with address and undefined-behaviour sanitizers and the library's debug checks, and compiled with all warnings | Sanitizers and repeats flagged 0 of the 197 runs that built. Warnings flagged 3 failures and 17 passes | 41 runs in 8 build tasks did not build with the extra flags. The thread sanitizer cannot run in the evaluator's sandbox |
| Retrieval (RAG): the failure share of the most similar other tasks, by the wording of the task | 0.54 to 0.60 when the tasks are ranked | Only 17 of 48 tasks have any failure |
| How much of the task the public example exercises: functions it never calls, task sentences per check | 0.50 to 0.62 | |

**What the failures are.** The hidden-test logs show which check failed in each of the 43 runs.

- Ten tasks failed more than once. In 32 of their 36 failures the run failed the same check as the task's other failures. In 6 of the 10, every failure failed one check: `figure_chain` failed `f.host == -1` in all 6 runs, `workspace_scan` one line in all 5, `scratch_lease` one line in all 4.
- Each of these checks tests a requirement written in the task but not exercised by the public example. The `figure_chain` example, `Figure f{{2,3,5}}; f.erase(1); CHECK(f.steps == Lengths{5,5})`, checks one of about nine stated requirements and never sets a host. The failing hidden check, `f.host == -1`, tests when the host is cleared, which the task states in two sentences ("Remove the host only if its own step disappears", "Empty chains have no host").
- The same task's other runs reached the same moment and passed. So whether a run gets that requirement right is decided in code that both kinds of run produce. None of the facts above measure it: they count the edit, the checks and the reply, and none of them asks whether that requirement holds.

**What this means for narrowing.** On this record, nothing the harness can read or compute without a model call marks the failing runs better than chance. A fact that would mark them has to test the untested requirements. Two designs, both of which call a model:

- A reader that lists, once per task, the requirements the public example does not exercise. About 48 calls, about 0.1M tokens. It can only narrow by task.
- A reader that checks the run's code against those requirements at the clean pass. About 238 calls, about 1.2M tokens on this record. It is close to a candidate rule itself, since a rule could do the same and act on the answer.

Either can be scored against the 43 stored failures before a rule uses it. The bar was set before any such test:

- a within-task AUC of at least 0.70 on the 70 failure-pass pairs that share a task;
- at least half the failures flagged, at no more than 35% of the passes.

**Agreement with published work.**

- Trajectory features add nothing beyond task difficulty: on 3,492 SWE runs the gain was -0.001 AUROC ([arXiv 2611.08285](https://arxiv.org/html/2611.08285)).
- About 30% of runs whose first self-test passed failed the hidden tests ([2611.22901](https://arxiv.org/html/2611.22901)).
- Retrieved past experience gave +2.7 points, not significant at p = 0.22 ([2610.27377](https://arxiv.org/abs/2610.27377)).

## Verification

| Check | Result |
|---|---|
| `reach_noise_selftest.py` (sampling coverage, staged order, 4 jobs, breaks, holds, slack), Mac and PC | All checks passed |
| `reach_selftest.py decide` on the PC | 7 of 7 |
| `tests/test_rrsi_rules.py`, `tests/test_luna_cli.py` | 26 passed on the Mac; files identical on the PC, which has no pytest |
| Hypergeometric bound coverage | Worst miss 0.0451 against 0.05 |

## What it does not show

- The staged test has not been run on the model. Its gain is simulated from stored outcomes and one same-state control of 30 runs.
- Why lone Luna calls mostly miss the cache is not settled. The data fit documented routing with a new key per process, but do not separate it from the number of machines holding the prefix or from load. Separating them costs model tokens.
- The Gemini CLI's fixed input and the local server's prefix reuse were not measured.
- The fact search covers one model, one record and 48 exposed families. A fact that fails here may still work with more failing families.
- The stored record is the December 16 adapter's, not the current state-aware route.

## What would change the decision

- A live staged test that advances a rule a full continuation then holds.
- A test of lone calls with a fixed cache key against a new key per process.
- A requirement reader that meets the bar above.
