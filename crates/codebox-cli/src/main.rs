mod bauhaus;
mod daemon;
mod markdown;
mod theme;
mod tui;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use codebox_cxx::{LanguageBackend, NativeCxxBackend, PythonAstBackend, SubprocessCodeBoxBackend};
use codebox_guardrails::TouchedLinesMap;
use codebox_rig_adapter::{
    FailureCapsule, FailureLedger, HarnessConfig, InteractiveSession, ModelProviderConfig,
    ModelStageRunner, SessionStore, TurnClassifierChoice, default_codebox_dir,
};
use codebox_runtime::{PermissionMode, WorkflowController};
use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const ORIGINAL_ARGS_ENV: &str = "CODEBOX_RIG_ORIGINAL_ARGS";

#[derive(Debug, Clone, Copy, ValueEnum)]
enum BackendChoice {
    Subprocess,
    NativeCxx,
    Python,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ModeChoice {
    Readonly,
    Write,
}

impl From<ModeChoice> for PermissionMode {
    fn from(m: ModeChoice) -> Self {
        match m {
            ModeChoice::Readonly => PermissionMode::ReadOnly,
            ModeChoice::Write => PermissionMode::WorkspaceWrite,
        }
    }
}

#[derive(Parser)]
#[command(
    name = "codebox-rig",
    version,
    about = "Coding-agent harness with deterministic guardrails, C++ code analysis and recorded sessions"
)]
struct Cli {
    /// Headless single-prompt execution (used by Harbor, Inspect AI, GEPA, and TRL)
    #[arg(short = 'p', long = "prompt")]
    prompt: Option<String>,

    /// Read one JSON string per line on stdin, emitting one result per turn in the same session.
    #[arg(long, conflicts_with = "prompt")]
    session_jsonl: bool,

    /// Emit structured JSON output on stdout
    #[arg(long)]
    json: bool,

    /// Accepted for scripts written when the kernel was optional: every prompt runs on Rig's kernel.
    #[arg(long)]
    kernel: bool,

    /// Write canonical RunTrace JSONL events (converted to Harbor ATIF-v1.8)
    #[arg(long = "trace-out")]
    trace_out: Option<PathBuf>,

    /// Disable automatic interactive session recording & Dropbox archiving
    #[arg(long = "no-session-log")]
    no_session_log: bool,

    #[arg(long = "resume", hide = true)]
    resume: Option<PathBuf>,

    /// Passive secret-scrubbed effect log JSONL path (rig-cassette compatible)
    #[arg(long = "cassette-out")]
    cassette_out: Option<PathBuf>,

    /// Optional turn profile TOML, including edit_reserve_tokens for budgeted local coder trials.
    #[arg(long = "turn-profile")]
    turn_profile: Option<PathBuf>,

    /// Replace repeated full file reads with references in outgoing requests.
    #[arg(long)]
    deduplicate_reads: bool,

    /// Optional inquiry system prompt override
    #[arg(long = "inquiry-prompt")]
    inquiry_prompt: Option<PathBuf>,

    /// Optional analyst system prompt override
    #[arg(long = "analyst-prompt")]
    analyst_prompt: Option<PathBuf>,

    /// Model provider override (claude-cli, agy-cli, bridge, gemini-cli, codex-cli, anthropic, gemini, openai)
    #[arg(long = "provider")]
    provider: Option<String>,

    /// Model name/alias override (e.g. sonnet, gemini-4-neon, gemini-4-hydrogen-high, gemini-2.5-flash)
    #[arg(long = "model")]
    model: Option<String>,

    /// Explicit session permission mode (readonly | write)
    #[arg(long = "mode", value_enum)]
    mode: Option<ModeChoice>,

    /// Use plain line-buffered REPL instead of the full-screen ratatui TUI
    #[arg(long)]
    plain: bool,

    /// Attach TUI client to an existing background daemon Unix socket
    #[arg(long = "attach")]
    attach: Option<PathBuf>,

    /// Disable automatic TUI hot-reloading when crates/codebox-cli sources change
    #[arg(long = "no-hot-reload")]
    no_hot_reload: bool,

    /// Open Rig's own terminal view in this process, in place of the daemon and its ratatui client
    #[arg(long = "rig-view")]
    rig_view: bool,

    #[arg(long = "daemon-socket", hide = true)]
    daemon_socket: Option<PathBuf>,

    #[arg(long = "ui-draft", hide = true)]
    ui_draft: Option<PathBuf>,

    /// Target project directory (defaults to current working directory)
    #[arg(long = "project-dir")]
    project_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Run design-rules and readability gates using subprocess, native-cxx, or python backend
    Gates {
        #[arg(long = "backend", value_enum, default_value_t = BackendChoice::NativeCxx)]
        backend: BackendChoice,
        /// CodeBox's folder; without it, the one `TREEJEV_PLUGIN_CODEBOX` names, a
        /// `~/Documents/GitHub/CodeBox` checkout, or the installed `codebox` plugin
        #[arg(long = "codebox-dir")]
        codebox_dir: Option<PathBuf>,
    },
    /// Benchmark native Rust tree-sitter-cpp + rayon scanning vs legacy subprocess gates
    Benchmark {
        /// CodeBox's folder; without it, the one `TREEJEV_PLUGIN_CODEBOX` names, a
        /// `~/Documents/GitHub/CodeBox` checkout, or the installed `codebox` plugin
        #[arg(long = "codebox-dir")]
        codebox_dir: Option<PathBuf>,
    },
    /// Manage outer 6-stage graph-flow workflows persisted in .codebox/workflows/<run_id>.json
    Workflow {
        #[command(subcommand)]
        action: WorkflowAction,
    },
    /// Append-only git-backed failure-capsule ledger (.codebox/eval-ledger/capsules/<id>.json)
    Ledger {
        #[command(subcommand)]
        action: LedgerAction,
    },
    /// Review, sync (Dropbox), and handpick recorded interactive sessions into eval capsules
    Sessions {
        #[command(subcommand)]
        action: SessionsAction,
    },
    /// Print active CODEBOX_ENGINE routing status
    Engine,
    /// Attach the TUI client to a running daemon session (latest live socket if omitted)
    Attach {
        /// Optional explicit Unix socket path
        socket: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum SessionsAction {
    /// List recorded sessions across local staging, local archive, and Dropbox
    List {
        #[arg(long)]
        json: bool,
    },
    /// Show the conversation transcript of a recorded session (pass --full for untruncated tool output)
    Show {
        id: String,
        #[arg(long)]
        full: bool,
        #[arg(long)]
        json: bool,
    },
    /// Handpick a session turn into .codebox/eval-ledger/capsules/ (defaults to split=evolve)
    Promote {
        id: String,
        /// 1-indexed user prompt number (defaults to the last user prompt)
        #[arg(long)]
        turn: Option<usize>,
        #[arg(long)]
        subject: String,
        #[arg(long)]
        cause: String,
        #[arg(long, default_value = "evolve")]
        split: String,
        /// Explicitly allow promoting into sealed heldout split
        #[arg(long = "allow-heldout")]
        allow_heldout: bool,
    },
    /// Archive pending local sessions into Dropbox and enforce local disk caps
    Sync,
}

#[derive(Subcommand)]
enum WorkflowAction {
    /// Start a new outer workflow run (pauses at Propose for human approval)
    Start {
        #[arg(long)]
        run_id: String,
        #[arg(long)]
        topic: String,
    },
    /// Resume a paused workflow run (pass --approve to advance past Propose)
    Resume {
        #[arg(long)]
        run_id: String,
        #[arg(long)]
        approve: bool,
    },
    /// Inspect persisted status and state of a workflow run
    Status {
        #[arg(long)]
        run_id: String,
    },
}

#[derive(Subcommand)]
#[allow(
    clippy::large_enum_variant,
    reason = "parsed once per process from the command line"
)]
enum LedgerAction {
    /// Record a secret-scrubbed failure capsule (never mutates harness code or prompts)
    Record {
        #[arg(long)]
        id: Option<String>,
        #[arg(long, default_value = "SequenceTree")]
        repo: String,
        #[arg(long, default_value = "HEAD")]
        commit: String,
        #[arg(long)]
        diff_path: Option<String>,
        #[arg(long)]
        prompt: String,
        #[arg(long, default_value = "code")]
        turn_profile: String,
        #[arg(long)]
        trace_path: Option<String>,
        #[arg(long)]
        subject: String,
        #[arg(long)]
        cause: String,
        #[arg(long, default_value = "auto")]
        split: String,
    },
    /// List recorded failure capsules in .codebox/eval-ledger/capsules/
    List {
        #[arg(long)]
        split: Option<String>,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    let mut cli = Cli::parse();
    let project_dir = cli
        .project_dir
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));

    if let Some(sock) = cli.attach.take() {
        return run_attached_tui_loop(sock, cli.ui_draft, !cli.no_hot_reload).await;
    }

    if let Some(cmd) = cli.command.take() {
        match cmd {
            Commands::Attach { socket } => {
                let sock = match socket {
                    Some(p) => p,
                    None => daemon::find_latest_live_socket().await.ok_or_else(|| {
                        anyhow::anyhow!("No live codebox-rig daemon socket found.")
                    })?,
                };
                return run_attached_tui_loop(sock, cli.ui_draft, !cli.no_hot_reload).await;
            }
            Commands::Engine => {
                let engine = std::env::var("CODEBOX_ENGINE").unwrap_or_else(|_| "rust".into());
                println!("{{\"active_engine\":\"{engine}\",\"binary\":\"codebox-rig\"}}");
                return Ok(());
            }
            Commands::Workflow { action } => {
                let config = build_harness_config(&cli, &project_dir)?;
                let run_id = match &action {
                    WorkflowAction::Start { run_id, .. }
                    | WorkflowAction::Resume { run_id, .. }
                    | WorkflowAction::Status { run_id } => run_id.clone(),
                };
                let traces = project_dir
                    .join(".codebox/workflows")
                    .join(format!("{run_id}-traces"));
                let controller = WorkflowController::with_runner(
                    &project_dir,
                    std::sync::Arc::new(ModelStageRunner::new(config).with_trace_dir(traces)),
                )?;
                let report = match action {
                    WorkflowAction::Start { run_id, topic } => {
                        controller.start(&run_id, &topic).await?
                    }
                    WorkflowAction::Resume { run_id, approve } => {
                        controller.resume(&run_id, approve).await?
                    }
                    WorkflowAction::Status { run_id } => controller.status(&run_id).await?,
                };
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(());
            }
            Commands::Ledger { action } => {
                let ledger = FailureLedger::for_project(&project_dir);
                match action {
                    LedgerAction::Record {
                        id,
                        repo,
                        commit,
                        diff_path,
                        prompt,
                        turn_profile,
                        trace_path,
                        subject,
                        cause,
                        split,
                    } => {
                        let ts = SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(0);
                        let cap_id = id.unwrap_or_else(|| format!("cap-{ts}"));
                        let path = ledger.record(FailureCapsule {
                            id: cap_id.clone(),
                            timestamp: ts,
                            repo,
                            commit,
                            diff_path,
                            prompt,
                            turn_profile,
                            trace_path,
                            subject,
                            cause,
                            split,
                        })?;
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&serde_json::json!({
                                "status": "recorded",
                                "id": cap_id,
                                "path": path
                            }))?
                        );
                    }
                    LedgerAction::List { split } => {
                        let mut capsules = ledger.list()?;
                        if let Some(sp) = split {
                            capsules.retain(|c| c.split == sp);
                        }
                        println!("{}", serde_json::to_string_pretty(&capsules)?);
                    }
                }
                return Ok(());
            }
            Commands::Sessions { action } => {
                let store = SessionStore::from_env();
                match action {
                    SessionsAction::List { json } => {
                        let sessions = store.list_sessions()?;
                        if json {
                            println!("{}", serde_json::to_string_pretty(&sessions)?);
                        } else if sessions.is_empty() {
                            println!("No recorded sessions found.");
                            if let Some(dbx) = store.config().dropbox_sessions_dir() {
                                println!("Dropbox sessions folder: {}", dbx.display());
                            }
                        } else {
                            println!(
                                "{:<28} {:<13} {:<20} {:>7} {:>8}  FIRST PROMPT",
                                "SESSION ID", "STORAGE", "PROVIDER/MODEL", "PROMPTS", "BYTES"
                            );
                            for s in &sessions {
                                let pm = if s.model.is_empty() {
                                    s.provider.clone()
                                } else {
                                    format!("{}/{}", s.provider, s.model)
                                };
                                println!(
                                    "{:<28} {:<13} {:<20} {:>7} {:>8}  {}",
                                    s.session_id,
                                    s.storage_tier,
                                    pm,
                                    s.prompts_completed,
                                    s.size_bytes,
                                    s.first_prompt_preview
                                );
                            }
                        }
                    }
                    SessionsAction::Show { id, full, json } => {
                        let (path, events) = store.read_session(&id)?;
                        if json {
                            println!("{}", serde_json::to_string_pretty(&events)?);
                        } else {
                            println!(
                                "Session trace: {} ({} events)\n",
                                path.display(),
                                events.len()
                            );
                            let mut user_turn = 0usize;
                            for ev in &events {
                                if ev.source == "user" {
                                    user_turn += 1;
                                    println!("=== [Turn {user_turn}] USER ===");
                                    println!("{}\n", ev.message);
                                } else {
                                    println!("--- AGENT ---");
                                    if !ev.message.is_empty() {
                                        println!("{}", ev.message);
                                    }
                                    for tc in &ev.tool_calls {
                                        println!(
                                            "  [tool_call {}] {}({})",
                                            tc.id, tc.name, tc.arguments
                                        );
                                    }
                                    for ob in &ev.observations {
                                        let body = if full {
                                            ob.full_content.as_deref().unwrap_or(&ob.content)
                                        } else {
                                            &ob.content
                                        };
                                        let tag = if ob.full_content.is_some() && !full {
                                            " (truncated; pass --full for complete output)"
                                        } else if ob.full_content.is_some() && full {
                                            " (full untruncated)"
                                        } else {
                                            ""
                                        };
                                        println!("  [observation {}{tag}]\n{}\n", ob.call_id, body);
                                    }
                                    println!();
                                }
                            }
                        }
                    }
                    SessionsAction::Promote {
                        id,
                        turn,
                        subject,
                        cause,
                        split,
                        allow_heldout,
                    } => {
                        let cap_path = store.promote_to_capsule(
                            &id,
                            turn,
                            &subject,
                            &cause,
                            &split,
                            allow_heldout,
                            &project_dir,
                        )?;
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&serde_json::json!({
                                "status": "promoted",
                                "session": id,
                                "split": split,
                                "capsule_path": cap_path,
                            }))?
                        );
                    }
                    SessionsAction::Sync => {
                        let report = store.sync_pending()?;
                        println!("{}", serde_json::to_string_pretty(&report)?);
                    }
                }
                return Ok(());
            }
            Commands::Gates {
                backend,
                codebox_dir,
            } => {
                let codebox_dir = codebox_dir.unwrap_or_else(|| default_codebox_dir(&project_dir));
                let touched = TouchedLinesMap::new();
                let report = match backend {
                    BackendChoice::Subprocess => {
                        SubprocessCodeBoxBackend::new(&codebox_dir, &project_dir)
                            .verify_build_and_gates(&project_dir, &touched)
                            .await?
                    }
                    BackendChoice::NativeCxx => {
                        NativeCxxBackend::new(&project_dir)
                            .verify_build_and_gates(&project_dir, &touched)
                            .await?
                    }
                    BackendChoice::Python => {
                        PythonAstBackend
                            .verify_build_and_gates(&project_dir, &touched)
                            .await?
                    }
                };
                println!("{}", serde_json::to_string_pretty(&report)?);
                return Ok(());
            }
            Commands::Benchmark { codebox_dir } => {
                let codebox_dir = codebox_dir.unwrap_or_else(|| default_codebox_dir(&project_dir));
                let touched = TouchedLinesMap::new();

                let t0 = Instant::now();
                let native = NativeCxxBackend::new(&project_dir);
                let native_report = native
                    .verify_build_and_gates(&project_dir, &touched)
                    .await?;
                let native_ms = t0.elapsed().as_secs_f64() * 1000.0;

                let t1 = Instant::now();
                let sub = SubprocessCodeBoxBackend::new(&codebox_dir, &project_dir);
                let sub_report = sub.verify_build_and_gates(&project_dir, &touched).await?;
                let sub_ms = t1.elapsed().as_secs_f64() * 1000.0;

                let speedup = if native_ms > 0.0 {
                    sub_ms / native_ms
                } else {
                    0.0
                };
                let summary = serde_json::json!({
                    "project_dir": project_dir,
                    "native_cxx_ms": (native_ms * 100.0).round() / 100.0,
                    "subprocess_codebox_ms": (sub_ms * 100.0).round() / 100.0,
                    "speedup_x": (speedup * 100.0).round() / 100.0,
                    "native_checks": native_report.checks.len(),
                    "subprocess_checks": sub_report.checks.len(),
                });
                println!("{}", serde_json::to_string_pretty(&summary)?);
                return Ok(());
            }
        }
    }

    let config = build_harness_config(&cli, &project_dir)?;

    if cli.session_jsonl {
        let id = format!("session-{}", std::process::id());
        let mut session = InteractiveSession::new(id, config, cli.trace_out);
        for line in io::stdin().lock().lines() {
            let prompt: String = serde_json::from_str(&line?)?;
            let result = session.send(&prompt).await?;
            println!("{}", serde_json::to_string(&result)?);
            io::stdout().flush()?;
        }
        return Ok(());
    }

    if let Some(prompt) = cli.prompt {
        if cli.kernel {
            tracing::debug!("--kernel is not needed: every prompt runs on Rig's kernel");
        }
        let output = headless(config, &prompt, cli.trace_out.clone()).await?;

        if cli.json {
            println!("{}", serde_json::to_string_pretty(&output)?);
        } else {
            println!("{}", output.response);
        }
        return Ok(());
    }

    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let session_id = format!("codebox-rig-repl-{ts}");
    let session_store = SessionStore::from_env();
    let auto_archive = cli.trace_out.is_none() && !cli.no_session_log;
    let effective_trace_out = if auto_archive {
        Some(session_store.active_trace_path(&session_id))
    } else {
        cli.trace_out
    };

    if cli.rig_view {
        return rig_view(
            config,
            &session_id,
            effective_trace_out,
            auto_archive.then_some(&session_store),
        )
        .await;
    }

    if let Some(sock_path) = cli.daemon_socket {
        let restored = cli
            .resume
            .as_deref()
            .map(daemon::RestartState::load)
            .transpose()?;
        let (session, transcript) = match restored {
            Some(state) => (
                InteractiveSession::from_snapshot(state.session, config),
                Some(state.transcript),
            ),
            None => (
                InteractiveSession::new(session_id, config, effective_trace_out),
                None,
            ),
        };
        daemon::run_daemon(session, transcript, auto_archive, sock_path).await?;
        return Ok(());
    }

    if !cli.plain && io::stdin().is_terminal() && io::stdout().is_terminal() {
        let sock_path =
            daemon::default_socket_path(&format!("{session_id}-{}", std::process::id()));
        spawn_daemon_and_wait(&session_id, &sock_path).await?;
        return run_attached_tui_loop(sock_path, cli.ui_draft, !cli.no_hot_reload).await;
    }

    let restored = cli
        .resume
        .as_deref()
        .map(daemon::RestartState::load)
        .transpose()?;
    let (mut session, _transcript) = match restored {
        Some(state) => (
            InteractiveSession::from_snapshot(state.session, config),
            Some(state.transcript),
        ),
        None => (
            InteractiveSession::new(session_id.clone(), config, effective_trace_out),
            None,
        ),
    };

    println!(
        "codebox-rig interactive REPL | dir: {} | mode: {} | provider: {} ({}) | session_log: {}",
        session.project_dir().display(),
        session.permission_mode().as_str(),
        session.config().provider.provider,
        session.config().provider.model,
        if auto_archive {
            if session_store.config().dropbox_sessions_dir().is_some() {
                "on (staging -> Dropbox)"
            } else {
                "on (local bounded archive)"
            }
        } else {
            "custom/off"
        }
    );
    println!(
        "Commands: /cd <path>, /mode <readonly|write>, /provider <name> [model], /sessions, /capsule <subject> <cause>, /gates, /status, /clear, /help, /exit"
    );

    let stdin = io::stdin();
    let mut stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut line = String::new();

    loop {
        print!("\ncodebox-rig> ");
        stdout.flush()?;
        line.clear();
        let bytes = reader.read_line(&mut line)?;
        if bytes == 0 {
            println!();
            break;
        }
        let input = line.trim();
        if input.is_empty() {
            continue;
        }
        if let Some(rest) = input.strip_prefix("/cd ") {
            match session.set_project_dir(rest.trim()) {
                Ok(new_dir) => println!("Moved session directory to {}", new_dir.display()),
                Err(e) => eprintln!("error: {e}"),
            }
            continue;
        }
        if let Some(rest) = input.strip_prefix("/mode ") {
            match rest.trim().to_lowercase().as_str() {
                "readonly" | "read_only" | "ro" => {
                    session.set_permission_mode(PermissionMode::ReadOnly);
                    println!("Switched permission mode to read_only.");
                }
                "write" | "workspace_write" | "rw" => {
                    session.set_permission_mode(PermissionMode::WorkspaceWrite);
                    println!("Switched permission mode to workspace_write.");
                }
                other => eprintln!("Unknown mode `{other}` (use `readonly` or `write`)."),
            }
            continue;
        }
        if let Some(rest) = input.strip_prefix("/provider ") {
            let trimmed = rest.trim();
            let mut parts = trimmed.splitn(2, char::is_whitespace);
            if let Some(prov) = parts.next().filter(|s| !s.is_empty()) {
                let model = parts.next().map(str::trim).filter(|s| !s.is_empty());
                session.set_provider(prov, model);
                println!(
                    "Switched provider to {} ({})",
                    session.config().provider.provider,
                    session.config().provider.model
                );
            }
            continue;
        }
        if let Some(rest) = input.strip_prefix("/capsule ") {
            let mut parts = rest.trim().splitn(2, char::is_whitespace);
            let subject = parts.next().unwrap_or("").trim();
            let cause = parts.next().unwrap_or("").trim();
            if subject.is_empty() || cause.is_empty() {
                eprintln!("Usage: /capsule <subject> <cause>");
            } else {
                match session_store.promote_to_capsule(
                    session.session_id(),
                    None,
                    subject,
                    cause,
                    "evolve",
                    false,
                    session.project_dir(),
                ) {
                    Ok(path) => println!(
                        "Promoted last prompt to failure capsule: {}",
                        path.display()
                    ),
                    Err(e) => eprintln!("error: {e}"),
                }
            }
            continue;
        }
        match input {
            "/exit" | "/quit" => break,
            "/sessions" => {
                match session_store.list_sessions() {
                    Ok(list) if list.is_empty() => println!("No recorded sessions yet."),
                    Ok(list) => {
                        for s in list.iter().take(15) {
                            println!(
                                "  {} [{}] {}/{} prompts={} — {}",
                                s.session_id,
                                s.storage_tier,
                                s.provider,
                                s.model,
                                s.prompts_completed,
                                s.first_prompt_preview
                            );
                        }
                    }
                    Err(e) => eprintln!("error: {e}"),
                }
                continue;
            }
            "/help" => {
                println!(
                    "/cd <path>                Move active session directory (supports relative, absolute, or ~)"
                );
                println!("/mode <readonly|write>    Switch explicit session permission mode");
                println!(
                    "/provider <name> [model]  Switch CLI/API provider mid-session (e.g. /provider agy-cli gemini-4-hydrogen-high)"
                );
                println!(
                    "/sessions                 List recent recorded sessions (active, local archive, Dropbox)"
                );
                println!(
                    "/capsule <subj> <cause>   Handpick last prompt into .codebox/eval-ledger/capsules/ (evolve)"
                );
                println!(
                    "/gates                    Run native-cxx design-rules & readability gates"
                );
                println!(
                    "/status                   Show dir, mode, provider, model, history length, and touched files"
                );
                println!("/clear                    Reset conversation history");
                println!(
                    "/exit                     Quit interactive session and archive to Dropbox"
                );
                continue;
            }
            "/compact" => {
                let rep = session.compact_history(true);
                if rep.compacted {
                    println!(
                        "Compacted {} messages (~{} -> ~{} tokens; auto threshold {}).",
                        rep.dropped_messages,
                        rep.pre_tokens,
                        rep.post_tokens,
                        rep.effective_threshold
                    );
                } else {
                    println!(
                        "Nothing to compact ({}; ~{} tokens, auto threshold {}).",
                        rep.reason, rep.pre_tokens, rep.effective_threshold
                    );
                }
                continue;
            }
            "/clear" => {
                session.clear_history();
                println!("Conversation history cleared.");
                continue;
            }
            "/status" => {
                println!(
                    "dir={} mode={} provider={} model={} prompts={} history_msgs={} guardrail_interventions={} read_refs={} bytes_removed={} touched_files={:?}",
                    session.project_dir().display(),
                    session.permission_mode().as_str(),
                    session.config().provider.provider,
                    session.config().provider.model,
                    session.prompts_completed,
                    session.history_len(),
                    session.total_guardrail_interventions,
                    session.total_read_savings.references,
                    session.total_read_savings.bytes_removed,
                    session.touched_files
                );
                continue;
            }
            "/gates" => {
                let dir = session.project_dir().to_path_buf();
                let touched = TouchedLinesMap::new();
                let report = NativeCxxBackend::new(&dir)
                    .verify_build_and_gates(&dir, &touched)
                    .await?;
                println!("{}", serde_json::to_string_pretty(&report)?);
                continue;
            }
            _ => {}
        }

        match session.send(input).await {
            Ok(out) => {
                println!("\n{}", out.response);
                let history_note = session
                    .last_turn_history_note()
                    .map(|note| format!(" {note}"))
                    .unwrap_or_default();
                eprintln!(
                    "[dir={} perm={} turns={}{history_note} guardrails={} touched={}]",
                    out.project_dir.display(),
                    out.policy.permission_mode.as_str(),
                    out.turns_executed,
                    out.guardrail_interventions,
                    out.touched_files.len()
                );
            }
            Err(err) => {
                eprintln!("error: {err:#}");
            }
        }
    }

    if auto_archive && session.prompts_completed > 0 {
        let meta = session.build_metadata();
        if let Ok(rep) = session_store.finalize_session(session.session_id(), meta)
            && rep.archived
            && let Some(p) = rep.archive_path
        {
            eprintln!(
                "[session archived -> {} ({}, {} bytes)]",
                p.display(),
                rep.storage_tier,
                rep.size_bytes
            );
        }
    }
    Ok(())
}

async fn run_attached_tui_loop(
    sock_path: PathBuf,
    ui_draft: Option<PathBuf>,
    hot_reload: bool,
) -> Result<()> {
    match tui::run_tui_client(sock_path, ui_draft, hot_reload).await? {
        tui::TuiExit::Quit => Ok(()),
        tui::TuiExit::HotReload {
            socket_path,
            draft_path,
        } => Err(reopen_attached_tui(&socket_path, &draft_path, hot_reload)),
        tui::TuiExit::FullRestart(state_path) => Err(reopen_rebuilt_rig(&state_path)),
    }
}

async fn spawn_daemon_and_wait(session_id: &str, sock_path: &Path) -> Result<()> {
    use std::os::unix::process::CommandExt;
    if let Some(parent) = sock_path.parent() {
        fs::create_dir_all(parent)?;
    }
    if sock_path.exists() {
        let _ = fs::remove_file(sock_path);
    }

    let log_path = daemon::daemon_log_path(session_id);
    let stderr_stdio = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .map(Stdio::from)
        .unwrap_or_else(|_| Stdio::null());

    let exe = std::env::current_exe().context("could not locate codebox-rig binary")?;
    let mut cmd = std::process::Command::new(exe);
    cmd.args(daemon_args(std::env::args_os().skip(1), sock_path))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr_stdio)
        .process_group(0);

    let mut child = cmd
        .spawn()
        .context("failed to spawn background codebox-rig daemon")?;

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if tokio::net::UnixStream::connect(sock_path).await.is_ok() {
            return Ok(());
        }
        if let Ok(Some(status)) = child.try_wait() {
            anyhow::bail!(
                "background daemon exited prematurely with {status} (check {})",
                log_path.display()
            );
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    anyhow::bail!(
        "timed out waiting for daemon socket {} (check {})",
        sock_path.display(),
        log_path.display()
    );
}

/// This program's file as a path that can be run again after a rebuild replaced it. Linux then
/// names the running program's file `<path> (deleted)`, and the rebuilt program stands at `<path>`.
fn rebuilt_program() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    Ok(replaced_program_path(&exe).unwrap_or(exe))
}

fn replaced_program_path(exe: &Path) -> Option<PathBuf> {
    let replaced = exe.to_str()?.strip_suffix(" (deleted)")?;
    (!exe.exists()).then(|| PathBuf::from(replaced))
}

fn reopen_attached_tui(socket_path: &Path, draft_path: &Path, hot_reload: bool) -> anyhow::Error {
    use std::os::unix::process::CommandExt;
    let exe = match rebuilt_program() {
        Ok(exe) => exe,
        Err(err) => {
            return anyhow::Error::new(err).context("could not find the codebox-rig binary");
        }
    };
    let mut cmd = std::process::Command::new(exe);
    cmd.args(attach_args(socket_path, draft_path, hot_reload));
    if let Some(saved) = saved_original_args(&original_args()) {
        cmd.env(ORIGINAL_ARGS_ENV, saved);
    }
    let err = cmd.exec();
    anyhow::Error::new(err).context(format!(
        "could not hot-swap TUI; daemon is still running — reattach with `codebox-rig --attach {}`",
        socket_path.display()
    ))
}

/// The arguments the session was launched with. A hot-swapped TUI runs with only `--attach` and
/// `--ui-draft`, so the launch arguments travel in `ORIGINAL_ARGS_ENV` for a later full restart.
fn original_args() -> Vec<OsString> {
    if let Some(saved) = std::env::var_os(ORIGINAL_ARGS_ENV)
        && let Some(saved) = saved.to_str()
        && let Ok(args) = serde_json::from_str::<Vec<String>>(saved)
    {
        return args.into_iter().map(OsString::from).collect();
    }
    std::env::args_os().skip(1).collect()
}

fn saved_original_args(args: &[OsString]) -> Option<String> {
    let args: Option<Vec<&str>> = args.iter().map(|a| a.to_str()).collect();
    serde_json::to_string(&args?).ok()
}

fn reopen_rebuilt_rig(state_path: &Path) -> anyhow::Error {
    use std::os::unix::process::CommandExt;
    let exe = match rebuilt_program() {
        Ok(exe) => exe,
        Err(err) => {
            return anyhow::Error::new(err).context("could not find the codebox-rig binary");
        }
    };
    let err = std::process::Command::new(exe)
        .args(restart_args(original_args().into_iter(), state_path))
        .exec();
    anyhow::Error::new(err).context(format!(
        "could not reopen codebox-rig; the session is saved, resume it with `codebox-rig --resume {}`",
        state_path.display()
    ))
}

fn strip_flag_with_value(args: impl Iterator<Item = OsString>, flags: &[&str]) -> Vec<OsString> {
    let mut kept = Vec::new();
    let mut skip_value = false;
    for arg in args {
        if skip_value {
            skip_value = false;
            continue;
        }
        if let Some(s) = arg.to_str() {
            if flags.contains(&s) {
                skip_value = true;
                continue;
            }
            if flags.iter().any(|f| s.starts_with(&format!("{f}="))) {
                continue;
            }
        }
        kept.push(arg);
    }
    kept
}

fn daemon_args(args: impl Iterator<Item = OsString>, socket_path: &Path) -> Vec<OsString> {
    let mut kept = strip_flag_with_value(args, &["--daemon-socket", "--attach", "--ui-draft"]);
    kept.retain(|a| a != "--no-hot-reload");
    kept.push(OsString::from("--daemon-socket"));
    kept.push(socket_path.as_os_str().to_owned());
    kept
}

fn attach_args(socket_path: &Path, draft_path: &Path, hot_reload: bool) -> Vec<OsString> {
    let mut args = vec![
        OsString::from("--attach"),
        socket_path.as_os_str().to_owned(),
        OsString::from("--ui-draft"),
        draft_path.as_os_str().to_owned(),
    ];
    if !hot_reload {
        args.push(OsString::from("--no-hot-reload"));
    }
    args
}

fn restart_args(args: impl Iterator<Item = OsString>, state_path: &Path) -> Vec<OsString> {
    let mut kept = strip_flag_with_value(
        args,
        &["--resume", "--attach", "--ui-draft", "--daemon-socket"],
    );
    kept.push(OsString::from("--resume"));
    kept.push(state_path.as_os_str().to_owned());
    kept
}

/// The headless prompt on Rig's kernel, with the suite's trace.
async fn headless(
    config: HarnessConfig,
    prompt: &str,
    trace_out: Option<PathBuf>,
) -> Result<codebox_rig_adapter::HeadlessRunOutput> {
    use codebox_rig_adapter::kernel_run::{KernelRun, run_on_kernel};
    let session = "codebox-rig-headless";
    let tokio = tokio::runtime::Handle::current();
    let run = KernelRun::configured(config, session, prompt, tokio.clone()).await?;
    tokio::task::block_in_place(|| run_on_kernel(run, session, prompt, trace_out, tokio))
}

/// The session on Rig's own terminal view, in this process: one kernel app for every prompt of the session.
/// With `archive`, a session that sent a prompt is archived when the person quits.
async fn rig_view(
    config: HarnessConfig,
    session_id: &str,
    trace_out: Option<PathBuf>,
    archive: Option<&SessionStore>,
) -> Result<()> {
    use codebox_rig_adapter::kernel_models::SessionLinks;
    use codebox_rig_adapter::kernel_run::KernelRun;
    use codebox_rig_adapter::kernel_view::run_view;
    let started_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|since| since.as_secs())
        .unwrap_or(0);
    let tokio = tokio::runtime::Handle::current();
    let policy = codebox_rig_adapter::heuristic_turn_policy("", &config);
    let (project_dir, provider) = (config.project_dir.clone(), config.provider.clone());
    let run = KernelRun::with_policy(
        config,
        session_id,
        policy,
        SessionLinks::default(),
        tokio.clone(),
    )
    .await?;
    let traced = trace_out.clone();
    let report = tokio::task::block_in_place(|| run_view(run, session_id, traced, tokio))?;
    let Some(store) = archive.filter(|_| report.prompts() > 0) else {
        return Ok(());
    };
    let meta = codebox_rig_adapter::SessionMetadata {
        session_id: session_id.to_string(),
        started_at,
        ended_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|since| since.as_secs())
            .unwrap_or(started_at),
        project_dir: project_dir.display().to_string(),
        provider: provider.provider,
        model: provider.model,
        prompts_completed: report.prompts(),
        guardrail_interventions: report.refusals(),
        first_prompt_preview: codebox_rig_adapter::truncate_preview(&report.first_prompt(), 80),
        storage_tier: "active".to_string(),
        trace_file: trace_out
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default(),
        size_bytes: trace_out
            .as_ref()
            .and_then(|path| std::fs::metadata(path).ok())
            .map(|file| file.len())
            .unwrap_or(0),
    };
    if let Ok(archived) = store.finalize_session(session_id, meta)
        && archived.archived
        && let Some(path) = archived.archive_path
    {
        eprintln!(
            "[session archived -> {} ({}, {} bytes)]",
            path.display(),
            archived.storage_tier,
            archived.size_bytes
        );
    }
    Ok(())
}

/// The harness configuration every model path uses (headless, interactive, daemon, workflow):
/// project overrides, provider and model flags, permission mode, and the turn classifier.
fn build_harness_config(cli: &Cli, project_dir: &Path) -> Result<HarnessConfig> {
    let mut config = HarnessConfig::for_project(project_dir).with_overrides(
        cli.turn_profile.as_deref(),
        cli.inquiry_prompt.as_deref(),
        cli.analyst_prompt.as_deref(),
    )?;
    config.turn_profile_override.deduplicate_reads |= cli.deduplicate_reads;
    if let Some(provider) = cli.provider.clone() {
        let normalized = provider.to_lowercase();
        if cli.model.is_none() && std::env::var("CODEBOX_MODEL").is_err() {
            config.provider.model = ModelProviderConfig::default_model_for(&normalized);
        }
        config.provider.provider = normalized;
    } else if cli.prompt.is_none() && !config.provider.is_live_configured() {
        config.provider.provider = "claude-cli".to_string();
        if cli.model.is_none() && std::env::var("CODEBOX_MODEL").is_err() {
            config.provider.model = ModelProviderConfig::default_model_for("claude-cli");
        }
    }
    if let Some(model) = cli.model.clone() {
        config.provider.model =
            ModelProviderConfig::normalize_model_for(&config.provider.provider, &model);
    }
    if let Some(mode) = cli.mode {
        config.turn_profile_override.permission_mode = Some(mode.into());
    } else if cli.prompt.is_none() && config.turn_profile_override.permission_mode.is_none() {
        config.turn_profile_override.permission_mode = Some(PermissionMode::WorkspaceWrite);
    }
    config.cassette_out = cli.cassette_out.clone();
    config.turn_classifier = TurnClassifierChoice::from_env();
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_file_replaced_by_a_rebuild_is_run_from_its_own_path() {
        let gone = Path::new("/nowhere/target/release/codebox-rig (deleted)");
        assert_eq!(
            replaced_program_path(gone),
            Some(PathBuf::from("/nowhere/target/release/codebox-rig"))
        );
        assert_eq!(
            replaced_program_path(Path::new("/nowhere/target/release/codebox-rig")),
            None
        );
        let here =
            std::env::temp_dir().join(format!("codebox-rig-{} (deleted)", std::process::id()));
        fs::write(&here, "").unwrap();
        assert_eq!(replaced_program_path(&here), None);
        let _ = fs::remove_file(&here);
    }

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn scripts_that_still_pass_kernel_are_accepted() {
        let cli =
            Cli::try_parse_from(["codebox-rig", "-p", "hello", "--json", "--kernel"]).unwrap();
        assert!(cli.kernel && cli.prompt.as_deref() == Some("hello"));
    }

    #[test]
    fn restart_args_keep_the_original_arguments_and_add_resume() {
        let args = restart_args(
            os(&["--provider", "bridge", "--model", "gemini-4-neon"]).into_iter(),
            Path::new("/tmp/r.json"),
        );
        assert_eq!(
            args,
            os(&[
                "--provider",
                "bridge",
                "--model",
                "gemini-4-neon",
                "--resume",
                "/tmp/r.json"
            ])
        );
    }

    #[test]
    fn restart_args_replace_an_earlier_resume() {
        let args = restart_args(
            os(&[
                "--resume",
                "/tmp/old.json",
                "--plain-ish",
                "--resume=/tmp/older.json",
            ])
            .into_iter(),
            Path::new("/tmp/new.json"),
        );
        assert_eq!(args, os(&["--plain-ish", "--resume", "/tmp/new.json"]));
    }

    #[test]
    fn daemon_and_attach_args_strip_ui_only_flags() {
        let d = daemon_args(
            os(&[
                "--provider",
                "claude-cli",
                "--no-hot-reload",
                "--attach",
                "/tmp/x.sock",
            ])
            .into_iter(),
            Path::new("/tmp/d.sock"),
        );
        assert_eq!(
            d,
            os(&["--provider", "claude-cli", "--daemon-socket", "/tmp/d.sock"])
        );

        let a = attach_args(
            Path::new("/tmp/d.sock"),
            Path::new("/tmp/draft.json"),
            false,
        );
        assert_eq!(
            a,
            os(&[
                "--attach",
                "/tmp/d.sock",
                "--ui-draft",
                "/tmp/draft.json",
                "--no-hot-reload"
            ])
        );
    }
}
