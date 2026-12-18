# Budget stops can hide lost repairs

December 17, 2026. **Reject both early stops.** Either one appears to solve the [budget failure](2026-12-17-slate.md) if the evaluator checks functional grades alone. Each loses answers and stops useful work. The [follow-up](2026-12-17-gate-notice.md) tests preventing avoidable corrections at the first edit.

[Research and protocol](../guide/checkpoint.md) and [full results including both seed sets](2026-12-17-checkpoint.json). Keep the installed sequence 1 harness with the state-aware adapter. This research does not change the regular test route, raw budget, private confirmation or live-search hold.

## Where the proposed saving comes from

A CLI call reports input, including cached tokens, and output after it finishes. Current cost is observable before a follow-up. The next charge is unknown. The earlier control arm's largest charge was 87,330 across 379 calls. The revised arm exceeded that amount three times in 385 calls. Reserving the earlier maximum or half the 200,000-token allowance is an empirical precaution. Neither is an enforceable limit.

The experiment sent recorded actions through the signed worker. It used the real filesystem, permissions, gates and isolated public and independent verification. It tested every affected script and two unaffected controls, including a callback that lost mutable state. All 19 full scripts reproduced the original final file contents and grades. All 19 had a request hash difference. The original model saw a different release and adapter. This measures execution of recorded actions only. The charges below are historical prefix totals. No charges were removed from an actual ledger.

| Across 144 historical attempts | Original | Reserve 87,330 | Reserve 100,000 |
|---|---:|---:|---:|
| Early handoffs | 0 | 15 | 17 |
| Above reference | 3 | 0 | 0 |
| Functional passes | 118 | 118 | 118 |
| Answered passes | 112 | 104 | 102 |
| All normal answers | 135 | 125 | 123 |
| Native holds | 5 | 9 | 10 |
| Changed final patches relative to control | 0 | 2 | 3 |
| Calls | 385 | 368 | 361 |
| Tokens | 10,218,473 | 9,673,264 | 9,464,142 |

All attempts delivered an edit. The independent checks agreed on the 19 full scripts and 32 stops. Every stop froze the file contents before the local no-action notice, ran the worker's ordinary stop gate and required identical submitted content. The local notice is not a model answer. The native answered status on an ordinary call is itself a structural check, not proof that its prose is correct.

**The decisive counterexamples were passing repairs.** In chunk_codec.2.new and critical_routes.2.new an additional edit removed a prohibited comment. Stopping before that edit left both patches held. The larger reserve also cut a change on damage_sweep.2.new. The other two new holds under the smaller reserve were mapping_history.2.new and response_args.0.new. Both already ended budget-exhausted with ternary findings. Reporting all four as new holds distinguishes the two newly interrupted fixes from those two previously interrupted scripts.

## Consequences for finding improvements

The [screen](../checkpoint_screen.py) reused all 48 families, three draws per family, the unchanged progressive schedule and 75,574,124 screening tokens plus separate unchanged checks. The original five-point scenario contains one useful proposal among eight. There is no useful proposal in the null scenario. Matching uses common seeds. Changing the endpoint changes the empirical donor distribution. The same five-point improvement is injected into each distribution. Historical elapsed times are carried through and cannot predict speed after a stop.

| Independent replication, 1,000 starts | Original | Reserve 87,330 | Reserve 100,000 |
|---|---:|---:|---:|
| Correct referral, functional grade | 7 | 631 | 637 |
| Correct referral, ordinary answer required | 4 | 539 | 524 |
| Wrong referral, ordinary answer required | 3 | 234 | 226 |
| Referral under zero gain, ordinary answer required | 5 | 587 | 591 |
| Mean million tokens including unchanged work, answer required | 12.70 | 72.12 | 70.59 |

The first seed set gave 3, 501 and 524 correct referrals on the answer-required measure. In replication 493 original starts hit the unchanged-work overrun gate and 491 more hit it during screening on this measure. A stopped screen spends less because fewer candidates are evaluated. Confirmation is additional. These referrals cannot authorize a parent change. Neither policy reaches 80% recovery even in simulation. Replaying the same empirical receipts repeatedly supplies no independent estimate of future overrun frequency.

## Reproduction

Use the evaluator's frozen directory under ~/runs/luna-checkpoint.6GskjDtC. The first generic ledger check omitted paired annotations. The paired auditor restores them. The first freeze in v1 stopped at call zero on six scripts because the archive encoded empty actions and escaped text differently. Its outputs remain in study. Checkpoint-2 verifies the original encoding, reconstructs the current typed actions and keeps its separate study2. No scored result was retried. A separate controller copy reproduced the complete 24,000 simulated decisions and summary digest c8011cac02b63f7bf06a78acc125443da7927e67908daa3aea77db5dc9c4fd9a.

Inside v2 use the following read-only comparison against the existing screen file. A new experiment needs a fresh directory, current signature, protocol and freeze. The working copy can differ from v2.

```sh
python3 checkpoint_screen.py ../study2 aa0acbb0798aff92b4b300ce0a07d374c5dac3222cf8ddd003ad2f27cccd1bc7 c8ff9ecca7f79a9e36fa046be4ec95eb56b958755711002ec2059bec3a01bd91 ../screen.json
```

[checkpoint.py](../checkpoint.py) implements the reserve and signed action replay. The optional argument to [cli_study.trial](../luna/cli_study.py) is limited to isolated replays. [Tests](../tests/test_checkpoint.py) cover boundaries, missing or changed evidence, local notice accounting, bounded retries and the difference between a grade and a completed answer. Reconsider a stop only with a real charge bound or a complete checked handoff, no lost answers or passing edits, cleared gate findings and independent funded comparisons including confirmation cost.
