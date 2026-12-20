# Fixing the proposal step: Luna writes situation rules

December 19, 2026, `rule-proposer-20261219`. Follows the void generation of the same day ([result](2026-12-19-generation.md), `reach-generation-void-20261219`). **The proposal step now produces testable changes: 4 of 4 Luna Low calls returned a usable rule on the first try, and the one screened changed requests in exactly the 23 stored runs its situation predicts.** No candidate was continued on the model. H0, the live hold and signed sequence 1 are unchanged.

Data: [rule-proposer-20261219](rule-proposer-20261219/). Builder folder `/home/codebox/scratch/rules.u6LYQkkh`; evaluator folder `/home/evaluator/runs/reach.Zu3ilBJx/rules1`.

## Why Luna made no usable edit on December 19

Each cause checked against the stored calls and the source.

| Cause | Evidence |
|---|---|
| Asked to write Rust it could not see | The edit call held the hypothesis and one 1,594-character window of `render_turn_prompt_with_system`. Round 1's idea needed the tool results, which that window does not touch; Luna returned `before` = `after` = `out.trim_end().to_string()\n}` (37 output tokens). Round 2 called `kernel_response::request_text` on assistant messages; it returns an empty string for any message that is not a user message, so the condition was never true. |
| Nothing checked the edit before the build | `rrsi/propose.py` checks scope and forbidden words only; the zero-token replay was run after the build and never shown to Luna. |
| The surface could not express the idea | Both hypotheses were "in situation X, tell the model Y". The three rendering windows can only do that by hand-coding a condition on rendered text. |
| The evidence pointed away from the largest reachable pool | The evidence listed situations after the first reply only, and described the clean-pass state as "fixed: the closing report is not sent to the model". A rule there reaches 238 runs holding 43 stored failures, the largest pool any rule can reach. |
| The Luna test host could not read today's tool catalog | `catalog()` in `luna/cli_host.py` expected exactly three lines under `## Workspace Tools`; builds since `dba182c` write four, so a Luna test of today's source would offer the model no operations. This did not affect the December 19 generation, which used the frozen root. |

## What changed

- **Surface.** Luna now writes a situation rule, `when.<situation> = "message"` in the turn profile, instead of Rust. The harness adds the message to the next request when a run enters the situation (`kernel_situation.rs`, built in session 67f18c6c). No source edit, so no type to guess and nothing to compile per candidate.
- **Parent.** The frozen December 17 root plus the situation-rule support only ([patch](rule-proposer-20261219/situation-rules-on-frozen-root.patch), [module](rule-proposer-20261219/kernel_situation.rs), source `80ceb07f`, binary `e86a9466`). Release build, boundary check and 403 workspace tests passed in a clean cache.
- **Proposer.** `rrsi/rules.py` and `rule_generation.py`. The evidence counts, per situation, the stored runs where it was followed by another request (only there can a rule act), their stored failures and passes, and the December 18 same-state control. The answer is checked before anything runs (fields, one ASCII line, no project names, no reference to grading, a reach holding at least the needed failures, no repeat of a rejected rule); an unusable answer goes back to the model with its reason, up to three calls.
- **Host.** `catalog()` reads any number of instruction lines before the tool list, and a catalog heading with no readable tools now fails instead of sending an empty work order.

## Verification, zero model tokens unless stated

| Check | Result |
|---|---|
| Parent with rule support and no rule, replayed on the 286 stored runs | 286 identical, 0 errors |
| Probe rule at `edit_public_fail` | Reach 23 runs, 8 stored failures; the same 23 runs the bank predicts |
| Probe rule at `edit_public_pass_clean` | Reach 239 runs, 43 stored failures; the 238 predicted plus 1 |
| Request text of a reached run | One added turn after the tool results: `[Output of plugin situation-rule, not the user's words]` and the message. "The message to answer" still names the user's request |
| Fixed `catalog()` on the 718 stored requests | 718 read the same tools as before, none raises; today's first request gives 10 tools (was 0) |
| `tests/test_rrsi_rules.py`, `tests/test_luna_cli.py` and the Luna host tests | 84 passed on the Mac; files identical on the PC, which has no pytest |
| Luna Low, four proposal calls (Codex CLI 0.178.0) | 4 usable rules on the first call; 14,830 to 15,079 tokens each (59,919 in all), 7 to 8 seconds |
| Luna's first rule, replayed | Reach 23 runs, 8 stored failures and 15 passes at risk; one live continuation each would cost about 1,096,898 tokens |

## What it does not show

- **Whether a rule helps.** No rule was continued on the model.
- **Proposal quality.** All four rules chose `edit_public_fail`. Its reach holds 8 failures against 6 net passes needed, and the unchanged harness itself lost 3 of 8 stored passes when continued from that state on December 18, so a gain large enough is unlikely there. Three of the four calls had that measurement; Luna chose the same situation. The clean-pass state (43 failures in reach) was not chosen.
- **The current Luna test route.** The stored record is still the December 16 adapter's (`reach-generation-void-20261219`). 34 of its failures are runs that ended without an edit; no situation rule can reach them, and the state-aware adapter already removed that failure.
- **Agreement of labels.** In 8 of 239 runs the kernel and the bank disagree on whether the state after an edit holds a finding: the bank counts a finding anywhere in the reply, the kernel only after the last edit.
- **Rule message format.** The kernel writes no newline between the plugin header and the message. Cosmetic; left to the session that owns `kernel_situation.rs`.

## What would change the decision

- A live generation needs the owner's token ceiling and a stored record on the current Luna test route; until then a rule can be proposed and screened at zero tokens but not judged.
- If rules keep landing on situations that cannot clear the bar, the proposer needs the bar stated per situation as the best net gain after chance losses, computed from the same-state control.
- If a live rule's reach result disagrees with a whole-run check, reach verdicts stop counting for acceptance, as `reach-evaluation-20261218` already says.
