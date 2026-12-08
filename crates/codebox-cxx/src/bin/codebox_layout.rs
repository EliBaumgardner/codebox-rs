//! `codebox-layout`: declaration groups from the command line.
//!
//! - `codebox-layout pairs <root>...` writes one JSON line per neighbouring pair of same-type
//!   declarations: where it is, the features the model is given, and whether the author put a
//!   blank line there. The trainer (`eval-train/layout/train_declaration_groups.py`) reads it.
//! - `codebox-layout check <path>...` prints the blank lines the bundled model would open and
//!   the pairs it is not sure of, and changes nothing.
//! - `codebox-layout apply <path>...` opens the blank lines the model is sure of.

use codebox_cxx::layout::{
    FEATURE_NAMES, GroupModel, Verdict, decide_source, declaration_runs, divide, pair_features,
};
use rayon::prelude::*;
use serde_json::json;
use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const SOURCE_EXTENSIONS: [&str; 7] = ["h", "hh", "hpp", "c", "cc", "cpp", "cxx"];
const SKIPPED_FOLDERS: [&str; 5] = ["build", "target", "node_modules", "_deps", "Builds"];
const USAGE: &str =
    "usage: codebox-layout pairs <root>... | check <path>... | apply <path>... | features";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let Some((command, paths)) = arguments.split_first() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let outcome = match command.as_str() {
        "features" => {
            println!("{}", FEATURE_NAMES.join("\n"));
            Ok(())
        }
        "pairs" if !paths.is_empty() => write_pairs(paths),
        "check" if !paths.is_empty() => run_model(paths, false),
        "apply" if !paths.is_empty() => run_model(paths, true),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("codebox-layout: {message}");
            ExitCode::FAILURE
        }
    }
}

fn source_files(path: &Path, found: &mut Vec<PathBuf>) {
    if path.is_file() {
        let is_source = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| SOURCE_EXTENSIONS.contains(&e));
        if is_source {
            found.push(path.to_path_buf());
        }
        return;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let skipped = name.starts_with('.')
            || name.starts_with("cmake-build")
            || SKIPPED_FOLDERS.contains(&name.as_ref());
        if !skipped {
            source_files(&entry.path(), found);
        }
    }
}

fn files_under(paths: &[String]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for path in paths {
        source_files(Path::new(path), &mut found);
    }
    found.sort();
    found
}

fn write_pairs(roots: &[String]) -> Result<(), String> {
    let mut out = BufWriter::new(io::stdout().lock());
    for root in roots {
        let rows: Vec<String> = files_under(std::slice::from_ref(root))
            .par_iter()
            .flat_map_iter(|file| {
                let source = fs::read_to_string(file).unwrap_or_default();
                let runs = declaration_runs(&source).unwrap_or_default();
                let shown = file
                    .strip_prefix(root)
                    .unwrap_or(file)
                    .display()
                    .to_string();
                let mut rows = Vec::new();
                for run in runs {
                    let cuts = run.cut_before.iter().filter(|cut| **cut).count();
                    for index in 0..run.declarations.len() - 1 {
                        let second = &run.declarations[index + 1];
                        rows.push(
                            json!({
                                "root": root,
                                "file": shown,
                                "line": second.line,
                                "run": format!("{shown}:{}", run.declarations[0].line),
                                "length": run.declarations.len(),
                                "run_cuts": cuts,
                                "first": run.declarations[index].name,
                                "second": second.name,
                                "cut": run.cut_before[index + 1],
                                "features": pair_features(&run, index),
                            })
                            .to_string(),
                        );
                    }
                }
                rows
            })
            .collect();
        for row in rows {
            writeln!(out, "{row}").map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn run_model(paths: &[String], apply: bool) -> Result<(), String> {
    let model = GroupModel::bundled().map_err(|e| e.to_string())?;
    let (mut opened, mut unsure, mut changed) = (0usize, 0usize, 0usize);
    for file in files_under(paths) {
        let source = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
        if apply {
            let divided = divide(&source, &model, None).map_err(|e| e.to_string())?;
            if !divided.opened.is_empty() {
                fs::write(&file, &divided.source)
                    .map_err(|e| format!("{}: {e}", file.display()))?;
                changed += 1;
            }
            opened += divided.opened.len();
            unsure += divided.unsure.len();
            continue;
        }
        for decision in decide_source(&source, &model).map_err(|e| e.to_string())? {
            if decision.already_cut || decision.verdict == Verdict::Keep {
                continue;
            }
            let word = match decision.verdict {
                Verdict::Cut => {
                    opened += 1;
                    "blank line above"
                }
                _ => {
                    unsure += 1;
                    "unsure"
                }
            };
            println!(
                "{}:{}: {word} ({:.2})",
                file.display(),
                decision.line,
                decision.score
            );
        }
    }
    let verb = if apply { "opened" } else { "would open" };
    println!("{verb} {opened} blank lines, {unsure} pairs left unsure, {changed} files written");
    Ok(())
}
