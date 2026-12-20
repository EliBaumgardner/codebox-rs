# How a real gain can hide a regression

Consider six equally weighted areas. A candidate loses five points in one and gains seven in each of the other five. Its mean gain is still five points. This is the `cascade` scenario in [winner_study.py](../../eval-train/rrsi/winner_study.py).

[Recorded validation](../../eval-train/results/2026-12-17-winner.json) compared the same frozen candidate using two outcome generators. Read `validation.pooled`, selecting one candidate, uniform weighting, efficiency pricing and 258 primary families.

| Condition | Attempts grouped in threes | Individual draws |
|---|---:|---:|
| Broad gain accepted | 2,716/3,000 | 2,389/3,000 |
| Unchanged accepted | 101/3,000 | 97/3,000 |
| Concealed loss accepted | 258/1,500 | 329/1,500 |

The last row matters even though unchanged false alarms were uncommon. With four times the ceiling, concealed losses passed in 14/1,500 and 26/1,500 simulations. That is a separate price point. Neither panel measures accumulated risk in a live search.

A safety check can require acceptable retention without requiring every unaffected subsystem to improve.

[Independent procedure](winner-study.md), [Evidence index](README.md)
