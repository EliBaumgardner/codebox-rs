# Test fixtures

- `tree_eval/` holds synthetic cases written by CodeBox's Python `tree-eval` and by CPython itself: Python's string-seeded random, `json.dumps`, float `repr` and formats, a split, a score and a comparison. It is tracked.
- `flow/` holds values TreeJev's own TypeScript recorded (`record_flow.ts`, run with `npx tsx` from the TreeJev repository): function cases, broken flows, the protocol text and whole hook sessions through `runLane` in a synthetic project. `tests/flow_parity.rs` replays it. It is tracked.
- `ledger/` holds what CodeBox's Python ledger did on a synthetic ledger and project (`record_ledger.py`, run with CodeBox on `PYTHONPATH`): statistics, read and write commands, reviews, batches, fingerprints, outcomes and argparse errors, with the files and git script that rebuild the project. `tests/ledger_parity.rs` replays it. It is tracked.
- `hub/` holds what the Python ledger did through its session-data hub sink on a local bare origin and blobless clone (`record_hub.py`). `tests/hub_parity.rs` replays it. It is tracked.
- `private/` is not tracked (`.gitignore`), because it holds a project's own trees and prompts:
  - `private/tree_parity/` has a project's trees and TreeJev's own `treejev run --mock` result for every branch of every tree and every probe. `tests/tree_parity.rs` and `tests/tree_load.rs` replay it.
  - `private/tree_eval/` has `tree-eval split` on a labelled study, plus `tree-eval run` over three probe sets in a mock-mode copy of the project. `tests/tree_eval.rs` replays it.
  - `private/flow/` has a project's real flow and what TreeJev's validation and protocol text make of it (`record_flow.ts` with a project root). `tests/flow_parity.rs` replays it.

Record `private/` with `treejev` and `tree-eval` on `PATH`:

```bash
python3 crates/codebox-runtime/tests/fixtures/record_private.py --project <project root> --study tooling/treejev/research/delegate_select
```

A test that needs `private/` prints `skipped: ... is missing` and stops when the folder is absent, so a clean clone still builds and runs its other tests. The parity claims in `README.md` and `ongoing-issues/decision-runtime-connections-open.md` rest on runs with `private/` present.
