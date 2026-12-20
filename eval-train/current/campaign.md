# Qualifying a compiled candidate

[prepare.check_diff](../../eval-train/promotion/prepare.py) permits a campaign to modify existing Rust sources in the CLI, adapter and runtime. The native parser remains fixed. A study adapter alone cannot qualify an executable.

1. The operator freezes the reviewed controller, source and patch hashes, model revision, image and finite budget. Keep private cases outside the candidate tree.
2. Build and verify in dedicated directories with the [preparer](../../eval-train/promotion/prepare.py) and [verifier](../../eval-train/promotion/verify.py). Reproduce the current release. Never target the installed binary during a review build.
3. [The campaign](../../eval-train/eval_suite/campaign.py) separates development, validation and retention families. Keep the incumbent and milestone distinct. Lock selection before examining private outcomes.
4. [The promotion gate](../../eval-train/promotion/campaign_gate.py) checks the frozen identities, selection and confirmation evidence. Inspect the holds, native controls and canary results before requesting review.

The [operator](../../eval-train/release_operator.py) can launch missing evaluation work during staging. Check the authorized reservation first. An arithmetic feasibility check only rules out impossible schedules.

[Campaign tests](../../eval-train/tests/test_campaign.py), [Promotion](promotion.md), [Evaluation index](README.md)
