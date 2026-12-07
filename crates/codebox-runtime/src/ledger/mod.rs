//! The eval ledger, as CodeBox's `treeval/ledger.py`, `ledger_store.py` and `ledger_stats.py` keep it: one JSON row per
//! label or verdict (a reviewed claim, a missed finding, a builder step, a tree decision, an alignment), the rates and
//! Wilson intervals read from them, the confidence floors a tree's labelled decisions support, and the realignment
//! records that track a fix to a failing worker.

pub mod commands;
pub mod hub;
pub mod stats;
pub mod store;

pub use commands::{CommandOutput, run_ledger_command, run_ledger_command_with_stdin};
pub use store::{LedgerSettings, Row, append, load, make_row, settings};
