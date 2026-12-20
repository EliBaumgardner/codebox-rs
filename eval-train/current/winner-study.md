# Independent candidate comparison

The [selector](../../eval-train/rrsi/winner.py) assesses a frozen candidate on independent work. A single preselected proposal goes directly to confirmation. Competing proposals share development cases, then the controller freezes one winner. Do not retest a runner-up after opening confirmation.

## Evidence

- Keep a separate protected panel. A protected failure, unknown charge or invalid attempt blocks acceptance.
- Compare verified first attempts by family on a balanced primary panel. Require positive aggregate gain, the historical floor, the two-point planning minimum and a directional family test at 0.05. Check cost per verified repair and the finite reservation.
- Check for strong harm in each of six areas at 0.05/6. Recheck the weakest area independently. A repeated decline blocks the uniform rule. The recheck cannot increase the primary score.
- Keep the candidate locked and report every hold. An accepted development proposal does not change the trusted parent.

## Reference design

The [archived counts](../../eval-train/results/2026-12-17-winner.json) use 258 primary families, three attempts per arm, 210 protected attempts per arm and a 78-family recheck. This is 2,436 assignments if one area is rechecked. The modeled ceiling of 2,592 includes spare capacity. Native validation must reserve all possible recheck panels and keep their lineages disjoint. The model resampled 45 historical families and provides no new independent projects.

Use the [current evidence](../../project/latest-results.md#accepting-a-frozen-proposal) for interpretation. In [winner_study.py](../../eval-train/rrsi/winner_study.py) the five-point area loss offset elsewhere is named `cascade`. The `hidden` scenario uses ten points. The ordinary budget did not resolve the five-point risk. Compare alternatives at equal cost. See [the hidden-loss example](../../docs/evidence/acceptance.md).

The [native adapter](../../eval-train/rrsi/winner_native.py) consumes verified assignments. The offline `python3 -B run_eval.py rrsi winner-study --help` command documents the frozen inputs. Keep discovery, conditional acceptance, inheritance and release rates separate.
