# Why 45 families can support a repeated comparison

The [paired precision preflight](../../eval-train/results/2026-12-19-precision/checks-precision.json) asks how often the screen detects a modeled five-percentage-point improvement on a fixed panel. It does not estimate how often a proposer invents one.

[The simulator](../../eval-train/paired/validate.py) uses six unchanged observations per family. For a family with four successes, its smoothed baseline probability is (4 + 0.5) / 7. Each simulated version draws repeatedly on that family. A comparison checks the complete panel after 6, 12 and at most 30 draws per arm.

The [test](../../eval-train/paired/rule.py) swaps the two versions' repeat vectors together within each family. Thirty draws of one task do not become thirty independent projects.

| Seed | Gains detected | Lower endpoint of 95% simulation interval | Unchanged false signals |
|---|---:|---:|---:|
| 20261227 | 1,740/2,000 | 85.45% | 79/2,000 |
| 20261228 | 1,744/2,000 | 85.66% | 68/2,000 |

The maximum is 45 × 30 × 2 = 2,700 assignments. Early stops can reduce spend. The interval describes simulation uncertainty under these assumptions. Transfer still requires new work.

[Paired procedure](paired-screen.md), [Evidence index](README.md)
