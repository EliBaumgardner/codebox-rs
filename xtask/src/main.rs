use anyhow::{Result, bail};
use cargo_metadata::MetadataCommand;
use clap::{Parser, Subcommand};

const FENCED_CRATE: &str = "codebox-rig-adapter";
const FORBIDDEN_DIRECT_DEPS: &[&str] = &[
    "rig-harness",
    "rig-ecs",
    "rig-tui",
    "rig-tools",
    "rig-basics",
    "rig-cassette",
    "rig-rmcp",
];

#[derive(Parser)]
#[command(
    name = "xtask",
    about = "Workspace maintenance and boundary verification tasks"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Verify pre-1.0 rig harness/ECS/TUI dependencies are fenced strictly inside codebox-rig-adapter
    CheckBoundaries,
}

fn check_boundaries() -> Result<()> {
    let metadata = MetadataCommand::new().no_deps().exec()?;
    let mut violations = Vec::new();

    for pkg in &metadata.packages {
        if pkg.name.as_str() == FENCED_CRATE {
            continue;
        }
        for dep in &pkg.dependencies {
            if FORBIDDEN_DIRECT_DEPS.contains(&dep.name.as_str()) {
                violations.push(format!(
                    "crate `{}` directly depends on fenced crate `{}` (only `{}` may depend on it)",
                    pkg.name, dep.name, FENCED_CRATE
                ));
            }
        }
    }

    if !violations.is_empty() {
        for v in &violations {
            eprintln!("BOUNDARY VIOLATION: {v}");
        }
        bail!(
            "{} workspace boundary violation(s) detected",
            violations.len()
        );
    }

    println!(
        "check-boundaries: OK — all pre-1.0 rig harness/ECS/TUI dependencies are fenced inside `{}`",
        FENCED_CRATE
    );
    Ok(())
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Commands::CheckBoundaries => check_boundaries(),
    }
}
