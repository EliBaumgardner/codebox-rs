//! The two halves of the boundary cases outside a run, for measuring how well a model writes them
//! (`ongoing-issues/cpp-evaluator-at-floor.md`): what the derivation is asked, and what its reply's cases do
//! against a header.
//!
//! - `boundary_cases prompt <request-file> <header>` prints the prompt `kernel_verification` sends for the
//!   request in `<request-file>` and `<header>`'s declarations.
//! - `boundary_cases run <reply-file> <header>` reads a model's reply from `<reply-file>`, takes its cases as
//!   the plugin does, runs them against `<header>` and prints one JSON object: the cases, each one's result
//!   and the note an edit's result would carry.

use std::path::Path;

use codebox_cxx::{CaseResult, declarations_only, run_boundary_cases};
use codebox_rig_adapter::kernel_verification::{cases_note, cases_of, derivation_prompt};
use serde_json::json;

fn main() -> anyhow::Result<()> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [mode, text, header] = arguments.as_slice() else {
        anyhow::bail!(
            "usage: boundary_cases prompt <request-file> <header> | boundary_cases run <reply-file> <header>"
        )
    };
    let text = std::fs::read_to_string(text)?;
    let source = std::fs::read_to_string(header)?;
    let header = Path::new(header);
    let name = header
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    match mode.as_str() {
        "prompt" => print!(
            "{}",
            derivation_prompt(&text, Path::new(&name), &declarations_only(&source)?)
        ),
        "run" => {
            let cases = cases_of(&text);
            let folder = header.parent().map(Path::to_path_buf).unwrap_or_default();
            let results = run_boundary_cases(&name, &source, &[folder], &cases);
            let rows: Vec<_> = cases
                .iter()
                .zip(&results)
                .map(|(case, result)| {
                    let (outcome, detail) = match result {
                        CaseResult::Held => ("held", String::new()),
                        CaseResult::Differs(returned) => ("differs", returned.clone()),
                        CaseResult::Faulted(why) => ("faulted", why.clone()),
                        CaseResult::NotRun(why) => ("not_run", why.clone()),
                    };
                    json!({"call": case.call, "expected": case.expected, "result": outcome, "detail": detail})
                })
                .collect();
            println!(
                "{}",
                json!({"cases": rows, "note": cases_note(Path::new(&name), &cases, &results, None)})
            );
        }
        other => anyhow::bail!("unknown mode `{other}`"),
    }
    Ok(())
}
