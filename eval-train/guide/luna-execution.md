# Running Luna Low with Codex CLI

The [continuous workflow](luna-workflow.md) supersedes the initial adapter below. See it for the revised task split, stopping procedure and downstream decisions.

The [first run](luna-cli-results.md) is closed. Do not resume it or reuse its directory. Plain Codex CLI is the control the owner requested. This measures two agent workflows. Neither is raw inference.

The [Mac host](../luna/cli_host.py) uses saved ChatGPT authentication and fixed ephemeral CLI invocations. No credential is copied to the PC. Both request `gpt-6-luna` and low reasoning effort. The CLI event stream supplies thread IDs and usage but does not attest to a backend snapshot. The signed-in Mac CLI version was 0.177.4. Its binary and host adapter digests are in `study/cli-plan.json`.

Plain CLI edits an isolated temporary workspace on the Mac. Its public check script relays source to the same pinned Linux compiler image because Apple Clang rejected an otherwise valid atomic shared pointer on `graph_delta`. The worker runs only the authorized public command and returns diagnostics. The final comparison grades saved files twice in independent Linux containers. Hidden checks are never sent to either solver. The Mac CLI sandbox and the isolated CodeBox worker are different execution environments.

For CodeBox, [the offline worker shim](../luna/cli_shim.py) forwards the rendered worker prompt to the Mac. The CLI shell is disabled and a typed action envelope carries function names and JSON arguments back to CodeBox. Only CodeBox executes those actions. Unstructured read-only CLI probes reported missing tools even after a prose clarification. A structured response without required text delivered a passing file but ended without an answer. The final adapter requires nonempty text. Both final probes passed. This adapter is part of the tested workflow. No production binary was modified.

The [CLI study](../luna/cli_study.py) uses the same frozen panel, image, binary, seed and 240-second solver deadline. It schedules up to twelve ordered triples concurrently and keeps the 45-minute stopping rule. CLI usage is reported after turns. In the CLI plan `token_cap` is null and `over_reference` flags attempts above 200,000 tokens. Use provider-reported totals and cached input. The zero usage on individual Rig CLI trace steps is not a provider count. Missing final usage stops dispatch and invalidates complete inference.

For a new independently approved run, build, plan and qualify in a fresh evaluator snapshot as below using twelve jobs. The Mac copy of `cli_host.py` must match the snapshot. Run it with an SSH command whose sole remote process is `python3 -u -m luna.cli_study probe study` in that snapshot. After verified delivery use the same command with `run` in place of `probe`. The SSH stream is reserved for the broker. Export no credentials. An incomplete study stays descriptive. Never reuse the API receipt for CLI authorization.

## Earlier direct API protocol

### Before spending an API block

Use [Luna Low](https://developers.openai.com/api/docs/models/gpt-6-luna) through Responses for both configurations. The model page restricts Chat Completions function calls to effort `none`. The PC relay accepts only `/v1/chat/completions` (`eval_suite/workers.py:104`). The desktop accuracy plan requires `coder` (`eval_suite/campaign.py:173`). The [controller](../luna/provider.py) now translates Rig function calls and their results on the evaluator side, requests a token count before inference and reconciles actual usage. It buffers provider output before returning Chat events. Qualify the live route before launch. A CLI agent cannot stand in for raw inference.

Freeze reviewed source for external use, grader, worker, binary, model revision if exposed, prompts, permissions, toolchain, order seed, concurrency and budgets. Log effective model, effort, usage and drift. Keep credentials and private tests outside workers. Check delivery once per route on an unscored fixture. Stop on a broken route.

The frozen plan allows 240 solver seconds and 200,000 total provider tokens per attempt. Archived maxima were 161,307 for CodeBox and 148,604 for plain CLI. At old mean times, 288 CodeBox and 144 CLI attempts would take 150 serial minutes or 15 at ideal ten-way throughput. Raw calls, file edits, grading and fixture construction are unmeasured.

Start with twelve triples inside block one, two per area and two of each order. Stop on invalid evidence, repeated delivery obstruction or a projection above 45 minutes for scored execution at qualified concurrency. Enforce that wall limit and preserve interruptions. No retries or replacements. See [the design](luna-baseline.md).

### Operating the API development study

The active snapshot lives under `~/runs/luna-low.nI6srCye` in the independent evaluator account. `run02` already has its plan, controls and offline probe. Use a fresh directory for any input change. On a new snapshot with the same approved binary, image and controller files, the offline steps from the evaluator directory are

```sh
python3 build_luna_panel.py panel
image=$(docker image inspect codebox-eval-worker:continuation --format '{{.Id}}')
python3 -m luna plan panel study --binary ./codebox-rig --image "$image" --jobs 6
python3 -m luna offline study
python3 -m luna qualify study
```

The controller checks out no external code. Only the generated workspace and request are model inputs. The worker sees a placeholder credential. The direct submission includes exact contents of every editable file in JSON. A missing file, extra key, duplicate key or prose outside that object produces no edit. The CodeBox path allows normal workspace tools. Unauthorized files invalidate the comparison. Model edits are graded twice using clean workers.

For the existing qualified snapshot, the operator must have authorized Responses API access through `OPENAI_API_KEY` in the controller environment. Never place a credential in the plan. The next command is `python3 -m luna probe run02`. It spends on two unscored live deliveries and must pass both. A scripted probe cannot create this receipt. Only then can `python3 -m luna run run02` start the 432 assignments. These commands are separate to prevent incidental inference or spend.

Use `python3 -m luna audit run02` to reconcile evidence. Reservations cannot run twice. Count any open reservation as interrupted and untouched work as unrun. Inspect `ledger.json`, `baseline.json` and individual result and usage files. Exit 2 indicates an incomplete baseline. The scheduler stops on invalid evidence, matching missing edits on both CodeBox copies of a task, the time checks or an uninformative first block. Running workers can finish grading during shutdown. An overrun leaves the study incomplete.

Only on a complete, published result use `python3 -m luna forecast run02 --seed 20261216`. Repeat with a different seed and varied `--repeats`, `--proposals`, `--invalid`, `--protected` and `--drift`. Probabilities use a half-success and half-failure for smoothing. Forecasts assume equal costs and one hypothetical protected task. They compare the paired signal with the production vetoes and report the smallest tested broad gain meeting the planning bounds, or null. They cannot authorize search.
