# What the simulator measures

The December 15 simulator lives in the PC checkout under `eval-train/simulate_evaluation.py`. See the [design discussion](../../eval-train/EVALUATION_PLAYBOOK.md) and the PC study in `eval-train/results/2026-12-15-design-study.md`. On the PC, run from `eval-train` with an unused output path.

```sh
python3 simulate_evaluation.py --design study.json --out design-review.json
```

`--summary` with `--frozen-plan` instead of `--design` replays recorded comparisons. A design study generates pass counts from assumed probabilities, then compares a paired statistical test with the calibration rule. Neither mode calls the coding model.

In 2,000 simulated studies with 48 independent families and three attempts per setup, the assumed per-attempt success rate rose from 50% to 70%. The paired test detected 1,908 gains. The calibration rule accepted zero. At least one development task scored lower in 1,999 studies, which alone would block acceptance in those studies.

`compare_designs` shortlisted designs using the paired test. Check `current_screen` separately. The smallest detectable improvement on real work remains unknown until [sampling](sampling.md) measures real variation.

[Evaluation guide](README.md)
