# Recovering an interrupted release

Use [the release store](../../eval-train/promotion/store.py) as the source of signed identities. A branch name or build timestamp does not identify the executable serving a session.

- **Before switching**, retain the incumbent object, candidate, reference, signed manifest and review packet. Inspect the expected live digest and sequence.
- **If transport stops**, inspect status and the pending transaction. Check signature validity and current bytes before attempting another install. Do not blindly sign the same work again.
- **If a post-switch probe fails**, verify the restored binary and launcher. Check existing sessions separately because a running process can still hold the earlier executable.
- **If bytes are unknown**, stop. Investigate external builds or reloads before attempting recovery. Keep signing keys on the evaluator account.

The [installer](../../eval-train/promotion/install.py) exposes status, recovery and rollback operations. Only status belongs in a routine identity check. The [shadow rehearsal](../../eval-train/rrsi/bench_pair.py) uses a disposable pointer. It verifies controller agreement and restores the prior pointer without moving production traffic.

[Promotion tests](../../eval-train/tests/test_promotion.py), [Promotion](promotion.md), [Evaluation index](README.md)
