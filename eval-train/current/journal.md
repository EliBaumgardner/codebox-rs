# Recovering a controller decision

[The recursive controller](../../eval-train/rrsi/controller.py) uses an exclusive journal for versioned study work. Its reservation and replay checks differ from a standalone reach sweep.

1. [reserve_work](../../eval-train/rrsi/lineage.py) records the study and reserved families and cases for applicable version 2 work. Reusing a retired allocation in another study fails.
2. `Journal.once` binds the operation name and input fingerprint to the previous event digest. On replay, an existing event supplies the saved result only if its identity matches.
3. `Journal.metered` records a reservation before the operation and its receipt afterward. A reservation without a receipt leaves spend unknown. Preserve it and stop. Reissuing it could buy the same work twice.
4. `finish` verifies that the replay consumed the recorded events. A changed result, duplicate response ID or broken chain needs investigation.

When an invocation exits successfully, still inspect the decision, holds and unsettled reservations. An empty set of eligible candidates can legitimately leave the initial harness in place.

[Controller tests](../../eval-train/tests/test_rrsi.py), [Accounting](../../eval-train/current/generation-cost.md), [Evaluation index](../../eval-train/current/README.md)
