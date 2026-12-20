# Reconcile the cost before comparing prices

The [live ledger](../../eval-train/results/2026-12-19-rrsi-luna/evidence.json) supports two independent checks of the same 1,551,624 tokens.

| Phase | Tokens |
|---|---:|
| Parent record | 1,321,440 |
| Proposal | 15,309 |
| Rule continuations | 91,989 |
| Unchanged retries | 122,886 |

The provider reported 592,404 fresh input, 921,563 cached input and 37,657 output tokens. The two continuation rows total 214,875 tokens and are already included. Adding that subtotal again would double-charge the comparison.

## What can be reused?

Replay can save a matching prefix. Its historical charge still belongs in a projection of the cost to run a complete repair. A changed adapter, policy or request can invalidate reuse. Missing meter fields remain unresolved.

The [clean-pass simulation](../../eval-train/results/records/2026-12-19-reach-cost.json) used a different bank. Exact stopping mainly saved work on ineffective proposals. Sampling saved work on useful ones but allowed more hidden damage. Those modeled numbers do not price the live rule above.

[Accounting procedure](accounting.md), [Evidence index](README.md)
