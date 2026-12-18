# Operating the installed proposal evaluator

Use the [development study](winner-study.md) to measure candidate acceptance. The [validation results](../results/2026-12-17-winner.md) distinguish direct comparisons, selection among several candidates, provisional exploration and confirmed parent changes.

## Installed operator

Run the relay from a versioned operator directory with a matching evaluator account. To pin the default for offline comparisons, put the absolute remote controller path on one line in a local file named `controller-path` beside `drive_rrsi.py`. An explicit absolute `--controller` takes precedence. Other operations still require an explicit controller. Configure local SSH aliases or pass the operator and developer destinations explicitly to the Luna driver. The public source uses generic aliases.

```sh
python3 -B drive_rrsi.py codebox-operator winner-study \
  /absolute/protocol.json /absolute/inventory /absolute/schedule.json /absolute/new-output
```

The four paths are on the evaluator host. Use a fresh output location. The relay runs the offline comparison and never starts the builder or the model host for this action. The native V2 workflow reads a predeclared finalist manifest and a separate budget as described in the study. A development win cannot install a new executable or authorize autonomous search.

## Verify the installation

Pin the matching source on both hosts and check the controller and qualification fingerprints against the stored study. The historical receipt inventory, task packs, local decision history, signed release records and host configuration are operator inputs. Keep them outside the public distribution. For a new supported workstation, supply the reviewed case packs, both the original and replacement families, and the local evaluation decision log before freezing a Luna repair panel. Do not manufacture an empty history.

Before switching the production operator, freeze the signed repair plan without dispatch. Replay the comparison on the installed path after switching and compare every row with the staged results. Retain the previous operator directory and its matched controller so a rollback can atomically restore the earlier pointer.

The December 17 installation reproduced 12,000 simulated decisions across eight batches. Both repair plans contained the same 432 assignments across 48 families. No model calls were made. The signed production executable stayed at sequence 1. These checks establish correct routing and repeatability only.
