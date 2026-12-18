# What we are looking into

Work that is planned or open, in order. Ideas nobody has planned are in [future avenues](../docs/FUTURE_AVENUES.md). When an item starts, finishes or is dropped, change it here and in [state](state.md) in the same session.

## Planned

The [multi-generation plan](../eval-train/guide/rrsi-multigen-plan.md) (`rrsi-multigen-plan-20261217`) has six stages. Stages 1 to 3 are built offline; stage 4 ran offline and missed qualification (`rrsi-multigen-hold-20261218`).

1. **Find an acceptance rule that passes both limits.** At least 80% lower bound for accepting a five-point gain, at most 5% upper bound for any false or unsafe advance, including hidden one-area losses. Reopen condition: a prospectively priced policy with a plausible route to both limits on matched current-root evidence.
2. **Qualify the locked procedure** on fresh seeds at 3, 10, 25, 50 and 100 rounds (stage 5).
3. **Run a three-round live pilot** on the PC builder with disjoint real families, an approved reservation and the recursive and fixed-base lanes side by side (stage 6). Needs step 2 and a rechecked release identity.

## Open problems the plan depends on

- **Task supply.** Hundreds of independent C++ families are needed; there are 45 complete ones.
- **Cost per decision.** About 2,500 assignments per independent decision; staged evaluation reduces modeled work (`rrsi-effort-20261218`).
- **Proposal quality.** No measurement of how often a real proposer produces a useful change.
- **Hidden regressions** at the ordinary budget.
- **Release identity.** Recheck the running desktop build before any production comparison (`release-drift-20261218`).

## Raised by the owner, not yet designed

- Use stored baselines instead of re-running the unchanged harness in every comparison, and review a proposal before testing it (2026-12-18).
- Accept an improvement to a small subsystem on concentrated evidence (2026-12-18).
- One evaluation mechanism shared by development and production (2026-12-18).

## Stopped, do not resume without a new reviewed design

- Local multi-generation loop (`local-multigen-stopped-20261218`).
- Budget stops (`rrsi-checkpoint-notice-20261217`) and the interrupted round-one comparison (`rrsi-round-one-held-20261217`).
