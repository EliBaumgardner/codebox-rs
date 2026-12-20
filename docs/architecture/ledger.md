# What is stored in each ledger?

A session, a failure case, a project decision and an evaluation reservation have different lifetimes.

| Store | Owner and meaning |
|---|---|
| [Failure capsules](../../crates/codebox-rig-adapter/src/ledger.rs) | A selected example includes repository, revision, prompt, subject, cause, split and optional trace or diff references. The project directory is `.codebox/eval-ledger/capsules/`. |
| [Runtime ledger](../../crates/codebox-runtime/src/ledger/mod.rs) | Project decision records, with [hub operations](../../crates/codebox-runtime/src/ledger/hub.rs) and statistics. |
| [Evaluation journal](../../eval-train/rrsi/lineage.py) | One study's ordered reservations, receipts and decisions. Replaying a completed entry must reproduce the stored inputs. |
| [Project log](../../project/history.md) | Why the team adopted, limited or superseded an evaluation decision. |

The capsule split function maps a deterministic hash into evolve, validation or held-out buckets. Check related projects, templates and exposure separately. Automatic tagging cannot establish independence. A selected failure is useful for diagnosis and regression even when it is ineligible for fresh confirmation.

[Ledger parity tests](../../crates/codebox-runtime/tests/ledger_parity.rs), [Trace handling](traces.md), [Map](README.md)
