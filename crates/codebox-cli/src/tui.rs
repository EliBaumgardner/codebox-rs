//! Native `ratatui` + `crossterm` interactive TUI wrapping `InteractiveSession`.
//!
//! Pure UI frontend: executes the exact same `InteractiveSession::send` / `run_multi_turn_agent`
//! / `codebox-guardrails` / `SubprocessCliDriver` pipeline as headless `-p` runs.

use anyhow::Result;
use codebox_cxx::{LanguageBackend, NativeCxxBackend};
use codebox_guardrails::TouchedLinesMap;
use codebox_rig_adapter::{
    context_window_for_model, expand_user_path, run_nudge_command, HeadlessRunOutput,
    InteractiveSession, SessionMetadata, SessionSnapshot, SessionStore, DEFAULT_MACOS_NOTIFY_CMD,
};
use codebox_runtime::PermissionMode;
use crossterm::{
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
        MouseEventKind,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState},
    Frame, Terminal,
};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::{mpsc, Mutex};
use tokio::task::JoinHandle;

const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const SELECTION_STYLE: Style = Style::new().bg(Color::Blue).fg(Color::White);

fn copy_to_clipboard(text: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let mut child = StdCommand::new("pbcopy")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("pbcopy unavailable: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(text.as_bytes())
                .map_err(|e| format!("pbcopy write failed: {e}"))?;
        }
        let output = child
            .wait_with_output()
            .map_err(|e| format!("pbcopy wait failed: {e}"))?;
        if output.status.success() {
            return Ok(());
        }
        return Err(format!(
            "pbcopy exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }

    #[cfg(not(target_os = "macos"))]
    {
        let candidates: &[(&str, &[&str])] = &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ];
        for (bin, args) in candidates {
            let Ok(mut child) = StdCommand::new(bin)
                .args(*args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            else {
                continue;
            };
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            if child.wait().is_ok_and(|s| s.success()) {
                return Ok(());
            }
        }
        Err("No clipboard utility found (tried wl-copy, xclip, xsel)".to_string())
    }
}

fn paste_from_clipboard() -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        let out = StdCommand::new("pbpaste")
            .output()
            .map_err(|e| format!("pbpaste unavailable: {e}"))?;
        if out.status.success() {
            return Ok(String::from_utf8_lossy(&out.stdout).to_string());
        }
        return Err(format!(
            "pbpaste exited with {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    #[cfg(not(target_os = "macos"))]
    {
        let candidates: &[(&str, &[&str])] = &[
            ("wl-paste", &["--no-newline"]),
            ("xclip", &["-selection", "clipboard", "-o"]),
            ("xsel", &["--clipboard", "--output"]),
        ];
        for (bin, args) in candidates {
            let Ok(out) = StdCommand::new(bin).args(*args).output() else {
                continue;
            };
            if out.status.success() {
                return Ok(String::from_utf8_lossy(&out.stdout).to_string());
            }
        }
        Err("No clipboard utility found (tried wl-paste, xclip, xsel)".to_string())
    }
}

fn format_compact_tokens(n: u64) -> String {
    if n < 1_000 {
        return n.to_string();
    }
    if n < 100_000 {
        let k = n as f64 / 1_000.0;
        let s = format!("{k:.1}");
        return format!("{}k", s.trim_end_matches(".0"));
    }
    if n < 1_000_000 {
        return format!("{}k", n / 1_000);
    }
    let m = n as f64 / 1_000_000.0;
    let s = format!("{m:.1}");
    format!("{}M", s.trim_end_matches(".0"))
}

fn context_usage_color(pct: u64) -> Color {
    if pct >= 90 {
        Color::LightRed
    } else if pct >= 70 {
        Color::Yellow
    } else {
        Color::LightCyan
    }
}


fn build_token_context_header_line(
    prompt_tokens: u64,
    completion_tokens: u64,
    context_tokens: u64,
    context_window: u64,
    estimated: bool,
    inner_width: usize,
) -> Line<'static> {
    let session_tokens = prompt_tokens + completion_tokens;
    let prefix = if estimated && (session_tokens > 0 || context_tokens > 0) {
        "~"
    } else {
        ""
    };
    let pct = if context_window > 0 {
        ((context_tokens as f64 / context_window as f64) * 100.0).round() as u64
    } else {
        0
    };
    let ctx_color = context_usage_color(pct);
    let label_style = Style::default()
        .fg(Color::White)
        .add_modifier(Modifier::BOLD);
    let tok_val_style = Style::default()
        .fg(Color::LightCyan)
        .add_modifier(Modifier::BOLD);
    let ctx_val_style = Style::default()
        .fg(ctx_color)
        .add_modifier(Modifier::BOLD);
    let sep_style = Style::default().fg(Color::DarkGray);

    let mut spans = vec![
        Span::styled(" Tokens: ", label_style),
        Span::styled(
            format!("{prefix}{}", format_compact_tokens(session_tokens)),
            tok_val_style,
        ),
    ];

    if inner_width >= 88 {
        spans.push(Span::styled(
            format!(
                " (in {prefix}{} / out {prefix}{})",
                format_compact_tokens(prompt_tokens),
                format_compact_tokens(completion_tokens),
            ),
            Style::default().fg(Color::Gray),
        ));
    }

    let sep = if inner_width >= 60 { "  |  " } else { " | " };
    spans.push(Span::styled(sep, sep_style));
    spans.push(Span::styled("Context: ", label_style));
    spans.push(Span::styled(
        format!(
            "{prefix}{}/{} ({pct}%)",
            format_compact_tokens(context_tokens),
            format_compact_tokens(context_window),
        ),
        ctx_val_style,
    ));

    if inner_width >= 60 {
        let bar_width = 10usize;
        let filled = ((pct.min(100) as usize * bar_width + 50) / 100).min(bar_width);
        let empty = bar_width - filled;
        spans.push(Span::styled("  [", sep_style));
        if filled > 0 {
            spans.push(Span::styled("█".repeat(filled), Style::default().fg(ctx_color)));
        }
        if empty > 0 {
            spans.push(Span::styled("░".repeat(empty), sep_style));
        }
        spans.push(Span::styled("]", sep_style));
    }

    Line::from(spans)
}

fn render_assistant_meta_spans(meta: &str) -> Vec<Span<'static>> {
    let base_style = Style::default().fg(Color::Gray);
    let tok_style = Style::default()
        .fg(Color::LightCyan)
        .add_modifier(Modifier::BOLD);

    let trimmed = meta.trim();
    let (has_open, inner) = match trimmed.strip_prefix('[') {
        Some(rest) => (true, rest),
        None => (false, trimmed),
    };
    let (has_close, inner) = match inner.strip_suffix(']') {
        Some(rest) => (true, rest),
        None => (false, inner),
    };

    let parts: Vec<&str> = inner.split_whitespace().collect();
    let mut spans = Vec::new();
    if has_open {
        spans.push(Span::styled("[", base_style));
    }

    let mut i = 0;
    while i < parts.len() {
        if i > 0 {
            spans.push(Span::styled(" ", base_style));
        }
        let part = parts[i];
        if part.starts_with("tok=") {
            spans.push(Span::styled(part.to_string(), tok_style));
            i += 1;
        } else if part.starts_with("ctx=") {
            let mut combined = part.to_string();
            let mut pct = 0u64;
            if let Some(next) = parts.get(i + 1) {
                if next.starts_with('(') && next.ends_with("%)") {
                    if let Ok(parsed) = next[1..next.len() - 2].parse::<u64>() {
                        pct = parsed;
                    }
                    combined.push(' ');
                    combined.push_str(next);
                    i += 1;
                }
            }
            spans.push(Span::styled(
                combined,
                Style::default()
                    .fg(context_usage_color(pct))
                    .add_modifier(Modifier::BOLD),
            ));
            i += 1;
        } else {
            spans.push(Span::styled(part.to_string(), base_style));
            i += 1;
        }
    }

    if has_close {
        spans.push(Span::styled("]", base_style));
    }
    spans
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CompletionItem {
    insert_text: String,
    display_label: String,
    description: String,
    runnable: bool,
}

#[derive(Debug, Clone, Default)]
struct CompletionMenu {
    title: String,
    items: Vec<CompletionItem>,
}

#[derive(Debug, Clone, Copy)]
struct TopCommandSpec {
    insert_text: &'static str,
    display_label: &'static str,
    description: &'static str,
    runnable: bool,
}

#[derive(Debug, Clone, Copy)]
struct ModelSpec {
    id: &'static str,
    description: &'static str,
}

#[derive(Debug, Clone, Copy)]
struct ProviderSpec {
    name: &'static str,
    aliases: &'static [&'static str],
    description: &'static str,
    models: &'static [ModelSpec],
}

const TOP_LEVEL_COMMANDS: &[TopCommandSpec] = &[
    TopCommandSpec {
        insert_text: "/cd ",
        display_label: "/cd <path>",
        description: "Move active session directory (Tab completes folders)",
        runnable: false,
    },
    TopCommandSpec {
        insert_text: "/mode ",
        display_label: "/mode <readonly|write>",
        description: "Switch session permission mode",
        runnable: false,
    },
    TopCommandSpec {
        insert_text: "/provider ",
        display_label: "/provider <name> [model]",
        description: "Switch CLI/API provider and model",
        runnable: false,
    },
    TopCommandSpec {
        insert_text: "/bridge ",
        display_label: "/bridge <status|nudge|port|timeout|delay>",
        description: "Inspect or configure desktop bridge & nudge settings",
        runnable: false,
    },
    TopCommandSpec {
        insert_text: "/sessions",
        display_label: "/sessions",
        description: "List recent recorded sessions (active, local archive, Dropbox)",
        runnable: true,
    },
    TopCommandSpec {
        insert_text: "/capsule ",
        display_label: "/capsule <subject> <cause>",
        description: "Handpick last prompt into .codebox/eval-ledger/capsules/ (evolve)",
        runnable: false,
    },
    TopCommandSpec {
        insert_text: "/gates",
        display_label: "/gates",
        description: "Run native-cxx design-rules & readability gates",
        runnable: true,
    },
    TopCommandSpec {
        insert_text: "/status",
        display_label: "/status",
        description: "Show active dir, mode, provider, model, history, and touched files",
        runnable: true,
    },
    TopCommandSpec {
        insert_text: "/clear",
        display_label: "/clear",
        description: "Reset conversation history and clear transcript",
        runnable: true,
    },
    TopCommandSpec {
        insert_text: "/help",
        display_label: "/help",
        description: "Show commands, providers, models, and keybindings",
        runnable: true,
    },
    TopCommandSpec {
        insert_text: "/restart",
        display_label: "/restart",
        description: "Rebuild codebox-rig and reopen it on the new build, keeping this conversation",
        runnable: true,
    },
    TopCommandSpec {
        insert_text: "/exit",
        display_label: "/exit",
        description: "Quit codebox-rig TUI",
        runnable: true,
    },
];

const MODE_OPTIONS: &[(&str, &str)] = &[
    (
        "readonly",
        "ReadOnly mode (foundation tools only; writes & shell omitted)",
    ),
    (
        "write",
        "WorkspaceWrite mode (guarded edit_file & run_shell enabled)",
    ),
];

const AGY_MODELS: &[ModelSpec] = &[
    ModelSpec {
        id: "gemini-4-hydrogen-high",
        description: "Gemini 4 Hydrogen High (default; CodeBox analyst/writer)",
    },
    ModelSpec {
        id: "gemini-4-hydrogen-xhigh",
        description: "Gemini 4 Hydrogen Extra-High (frontier reasoning)",
    },
    ModelSpec {
        id: "gemini-4-hydrogen-medium",
        description: "Gemini 4 Hydrogen Medium (balanced reasoning)",
    },
    ModelSpec {
        id: "gemini-4-hydrogen-low",
        description: "Gemini 4 Hydrogen Low (fast/cheap reasoning)",
    },
    ModelSpec {
        id: "gemini-4-carbon",
        description: "Gemini 4 Carbon",
    },
    ModelSpec {
        id: "gemini-4-argon",
        description: "Gemini 4 Argon",
    },
    ModelSpec {
        id: "claude-opus-4-6-thinking",
        description: "Claude Opus 4.6 Thinking (via agy)",
    },
    ModelSpec {
        id: "claude-sonnet-4-6",
        description: "Claude Sonnet 4.6 (via agy)",
    },
];

const CLAUDE_CLI_MODELS: &[ModelSpec] = &[
    ModelSpec {
        id: "sonnet",
        description: "Claude Sonnet (default; Claude Pro/Max)",
    },
    ModelSpec {
        id: "opus",
        description: "Claude Opus (frontier; Claude Pro/Max)",
    },
    ModelSpec {
        id: "haiku",
        description: "Claude Haiku (fast; Claude Pro/Max)",
    },
];

const GEMINI_CLI_MODELS: &[ModelSpec] = &[
    ModelSpec {
        id: "",
        description: "Use Gemini CLI configured default model",
    },
    ModelSpec {
        id: "gemini-2.5-pro",
        description: "Gemini 2.5 Pro",
    },
    ModelSpec {
        id: "gemini-2.5-flash",
        description: "Gemini 2.5 Flash",
    },
    ModelSpec {
        id: "gemini-4-neon",
        description: "Gemini 4 Neon",
    },
    ModelSpec {
        id: "gemini-4-hydrogen-high",
        description: "Gemini 4 Hydrogen High",
    },
];

const CODEX_CLI_MODELS: &[ModelSpec] = &[
    ModelSpec {
        id: "",
        description: "Use Codex CLI configured default model",
    },
    ModelSpec {
        id: "gpt-5.3-codex",
        description: "GPT-5.3 Codex",
    },
    ModelSpec {
        id: "gpt-5.2-codex",
        description: "GPT-5.2 Codex",
    },
    ModelSpec {
        id: "gpt-5-mini",
        description: "GPT-5 Mini",
    },
];

const ANTHROPIC_API_MODELS: &[ModelSpec] = &[
    ModelSpec {
        id: "claude-sonnet-4-6",
        description: "Claude Sonnet 4.6 (default)",
    },
    ModelSpec {
        id: "claude-opus-4-6",
        description: "Claude Opus 4.6",
    },
    ModelSpec {
        id: "claude-haiku-4-5",
        description: "Claude Haiku 4.5",
    },
];

const GEMINI_API_MODELS: &[ModelSpec] = &[
    ModelSpec {
        id: "gemini-2.5-flash",
        description: "Gemini 2.5 Flash (default)",
    },
    ModelSpec {
        id: "gemini-2.5-pro",
        description: "Gemini 2.5 Pro",
    },
    ModelSpec {
        id: "gemini-4-neon",
        description: "Gemini 4 Neon",
    },
    ModelSpec {
        id: "gemini-4-hydrogen",
        description: "Gemini 4 Hydrogen",
    },
];

const OPENAI_API_MODELS: &[ModelSpec] = &[
    ModelSpec {
        id: "gpt-5-mini",
        description: "GPT-5 Mini (default)",
    },
    ModelSpec {
        id: "gpt-5",
        description: "GPT-5",
    },
];

const BRIDGE_MODELS: &[ModelSpec] = &[
    ModelSpec {
        id: "gemini-4-neon",
        description: "Gemini 4 Neon via desktop HTTP + file bridge (default)",
    },
    ModelSpec {
        id: "gemini-4-hydrogen-high",
        description: "Gemini 4 Hydrogen High via desktop bridge",
    },
];

const PROVIDER_SPECS: &[ProviderSpec] = &[
    ProviderSpec {
        name: "claude-cli",
        aliases: &["claude_cli", "claude-code"],
        description: "Claude Pro/Max CLI (sonnet, opus, haiku)",
        models: CLAUDE_CLI_MODELS,
    },
    ProviderSpec {
        name: "agy-cli",
        aliases: &["agy", "antigravity", "gemini-pro"],
        description: "Antigravity CLI (hydrogen, carbon, argon, claude)",
        models: AGY_MODELS,
    },
    ProviderSpec {
        name: "bridge",
        aliases: &["desktop-bridge", "http-bridge"],
        description: "Localhost HTTP + file-drop bridge for Gemini desktop app (Neon)",
        models: BRIDGE_MODELS,
    },
    ProviderSpec {
        name: "gemini-cli",
        aliases: &["gemini_cli"],
        description: "Gemini CLI (Google Account)",
        models: GEMINI_CLI_MODELS,
    },
    ProviderSpec {
        name: "codex-cli",
        aliases: &["codex", "codex_cli"],
        description: "Codex CLI (ChatGPT Plus/Pro)",
        models: CODEX_CLI_MODELS,
    },
    ProviderSpec {
        name: "anthropic",
        aliases: &[],
        description: "Anthropic API (requires ANTHROPIC_API_KEY)",
        models: ANTHROPIC_API_MODELS,
    },
    ProviderSpec {
        name: "gemini",
        aliases: &[],
        description: "Gemini API (requires GEMINI_API_KEY)",
        models: GEMINI_API_MODELS,
    },
    ProviderSpec {
        name: "openai",
        aliases: &[],
        description: "OpenAI-compatible API (requires OPENAI_API_KEY)",
        models: OPENAI_API_MODELS,
    },
];

fn find_provider_spec(raw: &str) -> Option<&'static ProviderSpec> {
    let lower = raw.trim().to_lowercase();
    PROVIDER_SPECS
        .iter()
        .find(|p| p.name == lower || p.aliases.iter().any(|a| *a == lower))
}

fn model_completion_item(provider: &str, spec: &ModelSpec) -> CompletionItem {
    if spec.id.is_empty() {
        CompletionItem {
            insert_text: format!("/provider {provider}"),
            display_label: "(default)".to_string(),
            description: spec.description.to_string(),
            runnable: true,
        }
    } else {
        CompletionItem {
            insert_text: format!("/provider {provider} {}", spec.id),
            display_label: spec.id.to_string(),
            description: spec.description.to_string(),
            runnable: true,
        }
    }
}

fn search_all_provider_models(needle: &str) -> Vec<CompletionItem> {
    if needle.is_empty() {
        return Vec::new();
    }
    let mut prefix_matches = Vec::new();
    let mut sub_matches = Vec::new();
    for prov in PROVIDER_SPECS {
        for model in prov.models {
            if model.id.is_empty() {
                continue;
            }
            let id_lower = model.id.to_lowercase();
            let desc_lower = model.description.to_lowercase();
            let item = CompletionItem {
                insert_text: format!("/provider {} {}", prov.name, model.id),
                display_label: format!("{} {}", prov.name, model.id),
                description: model.description.to_string(),
                runnable: true,
            };
            if id_lower.starts_with(needle) || prov.name.starts_with(needle) {
                prefix_matches.push(item);
            } else if id_lower.contains(needle) || desc_lower.contains(needle) {
                sub_matches.push(item);
            }
        }
    }
    prefix_matches.extend(sub_matches);
    prefix_matches
}

fn complete_directories(fragment: &str, project_dir: &Path) -> CompletionMenu {
    let raw = fragment.trim_start();
    let (dir_prefix_str, name_prefix) = match raw.rfind('/') {
        Some(idx) => (&raw[..=idx], &raw[idx + 1..]),
        None => ("", raw),
    };
    let search_dir = if dir_prefix_str.is_empty() {
        project_dir.to_path_buf()
    } else {
        let expanded = expand_user_path(dir_prefix_str);
        if expanded.is_absolute() {
            expanded
        } else {
            project_dir.join(expanded)
        }
    };

    let name_lower = name_prefix.to_lowercase();
    let show_hidden = name_prefix.starts_with('.');
    let mut dirs: Vec<(String, PathBuf)> = Vec::new();

    if let Ok(entries) = std::fs::read_dir(&search_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if !show_hidden && name.starts_with('.') {
                continue;
            }
            if name_lower.is_empty() || name.to_lowercase().starts_with(&name_lower) {
                dirs.push((name, path));
            }
        }
    }
    dirs.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));

    let items = dirs
        .into_iter()
        .take(16)
        .map(|(name, full_path)| {
            let completed = format!("{dir_prefix_str}{name}");
            CompletionItem {
                insert_text: format!("/cd {completed}"),
                display_label: format!("{name}/"),
                description: full_path.display().to_string(),
                runnable: true,
            }
        })
        .collect();

    CompletionMenu {
        title: " Directories ".to_string(),
        items,
    }
}

fn complete_bridge_command(rest: &str) -> CompletionMenu {
    let trimmed = rest.trim_start();
    if let Some(nudge_rest) = trimmed.strip_prefix("nudge ") {
        let q = nudge_rest.trim().to_lowercase();
        let options = [
            ("/bridge nudge on", "on", "Enable configured nudge command", true),
            ("/bridge nudge off", "off", "Disable nudge command", true),
            (
                "/bridge nudge notify",
                "notify",
                "Use macOS desktop notification when a turn is waiting",
                true,
            ),
            (
                "/bridge nudge cmd ",
                "cmd <command>",
                "Set custom shell command to run when a turn is unclaimed",
                false,
            ),
            (
                "/bridge nudge test",
                "test",
                "Run configured nudge command once and show exit status",
                true,
            ),
        ];
        let items = options
            .into_iter()
            .filter(|(_, label, desc, _)| {
                q.is_empty()
                    || label.starts_with(&q)
                    || label.contains(&q)
                    || desc.to_lowercase().contains(&q)
            })
            .map(|(insert, label, desc, runnable)| CompletionItem {
                insert_text: insert.to_string(),
                display_label: label.to_string(),
                description: desc.to_string(),
                runnable,
            })
            .collect();
        return CompletionMenu {
            title: " Bridge Nudge ".to_string(),
            items,
        };
    }

    if trimmed.contains(char::is_whitespace) {
        return CompletionMenu::default();
    }

    let q = trimmed.to_lowercase();
    let subs = [
        (
            "/bridge status",
            "status",
            "Show bridge URL, request/response files, nudge, and timeout",
            true,
        ),
        (
            "/bridge nudge ",
            "nudge <on|off|notify|cmd|test>",
            "Configure or test the desktop nudge hook",
            false,
        ),
        (
            "/bridge port ",
            "port <number>",
            "Set localhost HTTP bridge port (default 7878)",
            false,
        ),
        (
            "/bridge timeout ",
            "timeout <secs>",
            "Set per-turn wait timeout in seconds (default 120)",
            false,
        ),
        (
            "/bridge delay ",
            "delay <ms>",
            "Set delay before firing nudge command (default 1500ms)",
            false,
        ),
    ];
    let items = subs
        .into_iter()
        .filter(|(_, label, desc, _)| {
            q.is_empty()
                || label.starts_with(&q)
                || label.contains(&q)
                || desc.to_lowercase().contains(&q)
        })
        .map(|(insert, label, desc, runnable)| CompletionItem {
            insert_text: insert.to_string(),
            display_label: label.to_string(),
            description: desc.to_string(),
            runnable,
        })
        .collect();
    CompletionMenu {
        title: " Bridge Settings ".to_string(),
        items,
    }
}

fn compute_completions(input: &str, project_dir: &Path) -> CompletionMenu {
    if !input.starts_with('/') || input.contains('\n') {
        return CompletionMenu::default();
    }

    // Stage: /bridge ...
    if let Some(rest) = input.strip_prefix("/bridge ") {
        return complete_bridge_command(rest);
    }

    // Stage: /cd <path>
    if let Some(rest) = input.strip_prefix("/cd ") {
        return complete_directories(rest, project_dir);
    }

    // Stage: /mode <readonly|write>
    if let Some(rest) = input.strip_prefix("/mode ") {
        let query = rest.trim().to_lowercase();
        let mut items = Vec::new();
        for (mode, desc) in MODE_OPTIONS {
            if query.is_empty()
                || mode.starts_with(&query)
                || mode.contains(&query)
                || desc.to_lowercase().contains(&query)
            {
                items.push(CompletionItem {
                    insert_text: format!("/mode {mode}"),
                    display_label: (*mode).to_string(),
                    description: (*desc).to_string(),
                    runnable: true,
                });
            }
        }
        return CompletionMenu {
            title: " Permission Mode ".to_string(),
            items,
        };
    }

    // Stage: /provider <provider> [model]
    if let Some(rest) = input.strip_prefix("/provider ") {
        let trimmed_start = rest.trim_start();
        if let Some(space_idx) = trimmed_start.find(char::is_whitespace) {
            let prov_raw = &trimmed_start[..space_idx];
            let model_query = trimmed_start[space_idx..].trim().to_lowercase();
            let Some(prov) = find_provider_spec(prov_raw) else {
                return CompletionMenu::default();
            };

            let mut prefix_matches = Vec::new();
            let mut sub_matches = Vec::new();
            for model in prov.models {
                if model_query.is_empty() {
                    prefix_matches.push(model_completion_item(prov.name, model));
                    continue;
                }
                let id_lower = model.id.to_lowercase();
                let desc_lower = model.description.to_lowercase();
                if id_lower.starts_with(&model_query) {
                    prefix_matches.push(model_completion_item(prov.name, model));
                } else if id_lower.contains(&model_query) || desc_lower.contains(&model_query) {
                    sub_matches.push(model_completion_item(prov.name, model));
                }
            }
            prefix_matches.extend(sub_matches);
            return CompletionMenu {
                title: format!(" Models for {} ", prov.name),
                items: prefix_matches,
            };
        }

        // Still selecting provider name (no space after provider yet)
        let prov_query = trimmed_start.to_lowercase();
        let mut prefix_matches = Vec::new();
        let mut sub_matches = Vec::new();
        for prov in PROVIDER_SPECS {
            let desc_lower = prov.description.to_lowercase();
            let item = CompletionItem {
                insert_text: format!("/provider {} ", prov.name),
                display_label: prov.name.to_string(),
                description: prov.description.to_string(),
                runnable: false,
            };
            if prov_query.is_empty()
                || prov.name.starts_with(&prov_query)
                || prov.aliases.iter().any(|a| a.starts_with(&prov_query))
            {
                prefix_matches.push(item);
            } else if prov.name.contains(&prov_query) || desc_lower.contains(&prov_query) {
                sub_matches.push(item);
            }
        }
        prefix_matches.extend(sub_matches);

        // If the user typed a model name directly after `/provider ` (e.g. `/provider hydrogen`),
        // surface matching provider+model commands directly.
        if prefix_matches.is_empty() && !prov_query.is_empty() {
            return CompletionMenu {
                title: " Matching Models ".to_string(),
                items: search_all_provider_models(&prov_query),
            };
        }

        return CompletionMenu {
            title: " Providers ".to_string(),
            items: prefix_matches,
        };
    }

    // Stage 1: top-level slash commands (no space yet)
    if input.contains(' ') {
        return CompletionMenu::default();
    }

    let query = input.trim().to_lowercase();
    let needle = query.trim_start_matches('/');
    let mut prefix_matches = Vec::new();
    let mut sub_matches = Vec::new();

    for spec in TOP_LEVEL_COMMANDS {
        let cmd_lower = spec.insert_text.trim().to_lowercase();
        let desc_lower = spec.description.to_lowercase();
        let item = CompletionItem {
            insert_text: spec.insert_text.to_string(),
            display_label: spec.display_label.to_string(),
            description: spec.description.to_string(),
            runnable: spec.runnable,
        };
        if query == "/" || cmd_lower.starts_with(&query) {
            prefix_matches.push(item);
        } else if !needle.is_empty() && (cmd_lower.contains(needle) || desc_lower.contains(needle)) {
            sub_matches.push(item);
        }
    }
    prefix_matches.extend(sub_matches);

    // Direct model shortcut search (e.g. `/hydrogen`, `/neon`, `/opus`)
    if prefix_matches.is_empty() && !needle.is_empty() {
        let model_shortcuts = search_all_provider_models(needle);
        if !model_shortcuts.is_empty() {
            return CompletionMenu {
                title: " Model Shortcuts ".to_string(),
                items: model_shortcuts,
            };
        }
    }

    CompletionMenu {
        title: " Commands ".to_string(),
        items: prefix_matches,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
enum EntryKind {
    User,
    Assistant { meta: String },
    System,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ChatEntry {
    kind: EntryKind,
    text: String,
}

enum WorkerEvent {
    TurnComplete(Result<HeadlessRunOutput, String>),
    GatesComplete(Result<String, String>),
    RestartBuilt(Result<(), String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoopState {
    Running,
    Quit,
    Restart,
}

pub enum TuiExit {
    Quit(SessionMetadata),
    Restart(PathBuf),
}

#[derive(Serialize, Deserialize)]
pub struct Transcript {
    entries: Vec<ChatEntry>,
    input_history: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub struct RestartState {
    pub session: SessionSnapshot,
    pub transcript: Transcript,
}

impl RestartState {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)?;
        let state = serde_json::from_str(&raw)?;
        fs::remove_file(path)?;
        Ok(state)
    }

    fn save(&self) -> Result<PathBuf> {
        let dir = std::env::temp_dir().join("codebox-rig");
        fs::create_dir_all(&dir)?;
        let path = dir.join(format!("restart-{}.json", self.session.session_id));
        fs::write(&path, serde_json::to_string(self)?)?;
        Ok(path)
    }
}

enum BuildProfile {
    Release,
    Debug,
}

struct RigBuild {
    workspace: PathBuf,
    exe: PathBuf,
    profile: BuildProfile,
}

impl RigBuild {
    fn locate() -> Option<Self> {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?.parent()?.to_path_buf();
        let exe = std::env::current_exe().ok()?;
        let profile_dir = exe.parent()?;
        let profile = match profile_dir.file_name()?.to_str()? {
            "release" => BuildProfile::Release,
            "debug" => BuildProfile::Debug,
            _ => return None,
        };
        let target_dir = fs::canonicalize(profile_dir.parent()?).ok()?;
        if target_dir != fs::canonicalize(workspace.join("target")).ok()? {
            return None;
        }
        Some(Self {
            workspace,
            exe,
            profile,
        })
    }

    async fn run(&self) -> Result<(), String> {
        let mut cmd = tokio::process::Command::new("cargo");
        cmd.args(["build", "-p", "codebox-cli", "--manifest-path"])
            .arg(self.workspace.join("Cargo.toml"));
        if let BuildProfile::Release = self.profile {
            cmd.arg("--release");
        }
        let output = cmd
            .output()
            .await
            .map_err(|e| format!("Could not run cargo ({e}); staying on the current build."))?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let lines: Vec<&str> = stderr.lines().collect();
        let tail = lines[lines.len().saturating_sub(40)..].join("\n");
        Err(format!("Build failed; staying on the current build.\n{tail}"))
    }

    fn is_stale(&self) -> bool {
        let Ok(built) = fs::metadata(&self.exe).and_then(|m| m.modified()) else {
            return false;
        };
        newest_source_time(&self.workspace.join("crates")).is_some_and(|newest| newest > built)
    }
}

fn newest_source_time(dir: &Path) -> Option<SystemTime> {
    let mut newest: Option<SystemTime> = None;
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        let candidate = if path.is_dir() {
            newest_source_time(&path)
        } else if path.extension().is_some_and(|ext| ext == "rs" || ext == "toml") {
            entry.metadata().and_then(|m| m.modified()).ok()
        } else {
            None
        };
        newest = newest.max(candidate);
    }
    newest
}

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> Result<Terminal<CrosstermBackend<io::Stdout>>> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(
            stdout,
            EnterAlternateScreen,
            EnableMouseCapture,
            EnableBracketedPaste
        )?;
        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend)?;
        Ok(terminal)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(
            stdout,
            LeaveAlternateScreen,
            DisableMouseCapture,
            DisableBracketedPaste
        );
    }
}

struct AppState {
    project_name: String,
    project_dir: PathBuf,
    provider: String,
    model: String,
    bridge_nudge_enabled: bool,
    last_mode: String,
    permission_mode: String,
    prompts_completed: usize,
    guardrail_interventions: usize,
    touched_files: usize,
    session_prompt_tokens: u64,
    session_completion_tokens: u64,
    context_tokens: u64,
    context_window: u64,
    tokens_estimated: bool,
    entries: Vec<ChatEntry>,
    input: String,
    cursor_byte: usize,
    selection_anchor: Option<usize>,
    input_scroll: u16,
    last_input_width: usize,
    last_input_inner: Rect,
    input_mouse_dragging: bool,
    input_history: Vec<String>,
    history_idx: Option<usize>,
    palette_idx: usize,
    palette_dismissed: bool,
    scroll_offset: u16,
    auto_scroll: bool,
    last_transcript_inner: Rect,
    wrapped_transcript_plain: Vec<String>,
    transcript_selection: Option<((usize, usize), (usize, usize))>,
    transcript_mouse_dragging: bool,
    clipboard_notice: Option<(String, Instant)>,
    busy_label: Option<String>,
    busy_since: Option<Instant>,
    spinner_idx: usize,
    loop_state: LoopState,
}

impl AppState {
    fn new(project_dir: PathBuf, provider: String, model: String) -> Self {
        let project_name = project_dir
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| project_dir.display().to_string());
        let context_window = context_window_for_model(&provider, &model);
        let welcome = format!(
            "Ready on {project_name}. Provider: {provider} ({model}).\n\
             Type a prompt and press Enter, or type `/` (or press Tab) to browse commands, providers, and models."
        );
        Self {
            project_name,
            project_dir,
            provider,
            model,
            bridge_nudge_enabled: false,
            last_mode: "ready".to_string(),
            permission_mode: "workspace_write".to_string(),
            prompts_completed: 0,
            guardrail_interventions: 0,
            touched_files: 0,
            session_prompt_tokens: 0,
            session_completion_tokens: 0,
            context_tokens: 0,
            context_window,
            tokens_estimated: false,
            entries: vec![ChatEntry {
                kind: EntryKind::System,
                text: welcome,
            }],
            input: String::new(),
            cursor_byte: 0,
            selection_anchor: None,
            input_scroll: 0,
            last_input_width: 80,
            last_input_inner: Rect::default(),
            input_mouse_dragging: false,
            input_history: Vec::new(),
            history_idx: None,
            palette_idx: 0,
            palette_dismissed: false,
            scroll_offset: 0,
            auto_scroll: true,
            last_transcript_inner: Rect::default(),
            wrapped_transcript_plain: Vec::new(),
            transcript_selection: None,
            transcript_mouse_dragging: false,
            clipboard_notice: None,
            busy_label: None,
            busy_since: None,
            spinner_idx: 0,
            loop_state: LoopState::Running,
        }
    }


    fn set_clipboard_notice(&mut self, msg: impl Into<String>) {
        self.clipboard_notice = Some((msg.into(), Instant::now()));
    }

    fn active_clipboard_notice(&self) -> Option<&str> {
        self.clipboard_notice.as_ref().and_then(|(msg, at)| {
            if at.elapsed() < Duration::from_millis(2500) {
                Some(msg.as_str())
            } else {
                None
            }
        })
    }

    fn input_selection_range(&self) -> Option<(usize, usize)> {
        let anchor = self.selection_anchor?.min(self.input.len());
        let cursor = self.cursor_byte.min(self.input.len());
        if anchor == cursor {
            None
        } else {
            Some((anchor.min(cursor), anchor.max(cursor)))
        }
    }

    fn selected_input_text(&self) -> Option<&str> {
        let (start, end) = self.input_selection_range()?;
        self.input.get(start..end)
    }

    fn normalized_transcript_selection(&self) -> Option<((usize, usize), (usize, usize))> {
        let (a, b) = self.transcript_selection?;
        if a == b {
            return None;
        }
        if a <= b {
            Some((a, b))
        } else {
            Some((b, a))
        }
    }

    fn selected_transcript_text(&self) -> Option<String> {
        let ((sr, sc), (er, ec)) = self.normalized_transcript_selection()?;
        if self.wrapped_transcript_plain.is_empty() {
            return None;
        }
        let max_row = self.wrapped_transcript_plain.len() - 1;
        let sr = sr.min(max_row);
        let er = er.min(max_row);
        let mut out = Vec::new();
        for row in sr..=er {
            let line = &self.wrapped_transcript_plain[row];
            let chars: Vec<char> = line.chars().collect();
            let from = if row == sr { sc.min(chars.len()) } else { 0 };
            let to = if row == er {
                ec.min(chars.len())
            } else {
                chars.len()
            };
            if from <= to {
                let piece: String = chars[from..to].iter().collect();
                out.push(piece);
            }
        }
        let joined = out.join("\n");
        if joined.is_empty() {
            None
        } else {
            Some(joined)
        }
    }

    fn selected_text(&self) -> Option<String> {
        if let Some(s) = self.selected_input_text() {
            return Some(s.to_string());
        }
        self.selected_transcript_text()
    }

    fn has_selection(&self) -> bool {
        self.input_selection_range().is_some() || self.normalized_transcript_selection().is_some()
    }

    fn clear_input_selection(&mut self) {
        self.selection_anchor = None;
    }

    fn clear_transcript_selection(&mut self) {
        self.transcript_selection = None;
    }

    fn clear_selection(&mut self) {
        self.selection_anchor = None;
        self.transcript_selection = None;
    }

    fn select_all_input(&mut self) {
        self.clear_transcript_selection();
        if self.input.is_empty() {
            self.selection_anchor = None;
            self.cursor_byte = 0;
        } else {
            self.selection_anchor = Some(0);
            self.cursor_byte = self.input.len();
        }
    }

    fn delete_input_selection(&mut self) -> bool {
        let Some((start, end)) = self.input_selection_range() else {
            self.selection_anchor = None;
            return false;
        };
        self.input.drain(start..end);
        self.cursor_byte = start;
        self.selection_anchor = None;
        self.history_idx = None;
        self.sync_palette_selection();
        true
    }

    fn cut_input_selection(&mut self) -> Option<String> {
        let text = self.selected_input_text()?.to_string();
        self.delete_input_selection();
        Some(text)
    }

    fn active_completions(&self) -> CompletionMenu {
        if self.palette_dismissed || self.busy_label.is_some() {
            return CompletionMenu::default();
        }
        compute_completions(&self.input, &self.project_dir)
    }

    fn sync_palette_selection(&mut self) {
        self.palette_dismissed = false;
        let count = compute_completions(&self.input, &self.project_dir).items.len();
        if count == 0 {
            self.palette_idx = 0;
        } else if self.palette_idx >= count {
            self.palette_idx = count - 1;
        }
    }

    fn palette_prev(&mut self) -> bool {
        let count = self.active_completions().items.len();
        if count == 0 {
            return false;
        }
        self.palette_idx = if self.palette_idx == 0 {
            count - 1
        } else {
            self.palette_idx - 1
        };
        true
    }

    fn palette_next(&mut self) -> bool {
        let count = self.active_completions().items.len();
        if count == 0 {
            return false;
        }
        self.palette_idx = (self.palette_idx + 1) % count;
        true
    }

    fn palette_autocomplete(&mut self) -> bool {
        if self.input.is_empty() && self.busy_label.is_none() {
            self.insert_char('/');
            return true;
        }
        let menu = self.active_completions();
        if menu.items.is_empty() {
            return false;
        }
        let chosen = &menu.items[self.palette_idx.min(menu.items.len() - 1)];
        self.input = chosen.insert_text.clone();
        self.cursor_byte = self.input.len();
        self.selection_anchor = None;
        self.palette_idx = 0;
        self.palette_dismissed = false;
        true
    }

    fn push_entry(&mut self, kind: EntryKind, text: impl Into<String>) {
        self.entries.push(ChatEntry {
            kind,
            text: text.into(),
        });
        self.auto_scroll = true;
    }

    fn insert_char(&mut self, c: char) {
        self.clear_transcript_selection();
        if self.input_selection_range().is_some() {
            self.delete_input_selection();
        } else {
            self.selection_anchor = None;
        }
        self.input.insert(self.cursor_byte, c);
        self.cursor_byte += c.len_utf8();
        self.history_idx = None;
        self.sync_palette_selection();
    }

    fn insert_str(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.clear_transcript_selection();
        if self.input_selection_range().is_some() {
            self.delete_input_selection();
        } else {
            self.selection_anchor = None;
        }
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        self.input.insert_str(self.cursor_byte, &normalized);
        self.cursor_byte += normalized.len();
        self.history_idx = None;
        self.sync_palette_selection();
    }

    fn begin_or_clear_selection(&mut self, extend: bool) {
        self.clear_transcript_selection();
        if extend {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.cursor_byte);
            }
        } else {
            self.selection_anchor = None;
        }
    }

    fn move_up(&mut self) -> bool {
        self.move_up_ext(false)
    }

    fn move_up_ext(&mut self, extend: bool) -> bool {
        let layout = layout_input(&self.input, self.cursor_byte, self.last_input_width);
        if layout.cursor_row == 0 {
            if extend && self.cursor_byte > 0 {
                self.begin_or_clear_selection(true);
                self.cursor_byte = 0;
                return true;
            }
            return false;
        }
        self.begin_or_clear_selection(extend);
        let target = &layout.lines[layout.cursor_row - 1];
        let target_slice = &self.input[target.byte_start..target.byte_end];
        let col_offset = target_slice
            .char_indices()
            .nth(layout.cursor_col)
            .map(|(idx, _)| idx)
            .unwrap_or(target_slice.len());
        self.cursor_byte = target.byte_start + col_offset;
        if extend && self.selection_anchor == Some(self.cursor_byte) {
            self.selection_anchor = None;
        }
        true
    }

    fn move_down(&mut self) -> bool {
        self.move_down_ext(false)
    }

    fn move_down_ext(&mut self, extend: bool) -> bool {
        let layout = layout_input(&self.input, self.cursor_byte, self.last_input_width);
        if layout.cursor_row + 1 >= layout.lines.len() {
            if extend && self.cursor_byte < self.input.len() {
                self.begin_or_clear_selection(true);
                self.cursor_byte = self.input.len();
                return true;
            }
            return false;
        }
        self.begin_or_clear_selection(extend);
        let target = &layout.lines[layout.cursor_row + 1];
        let target_slice = &self.input[target.byte_start..target.byte_end];
        let col_offset = target_slice
            .char_indices()
            .nth(layout.cursor_col)
            .map(|(idx, _)| idx)
            .unwrap_or(target_slice.len());
        self.cursor_byte = target.byte_start + col_offset;
        if extend && self.selection_anchor == Some(self.cursor_byte) {
            self.selection_anchor = None;
        }
        true
    }

    fn backspace(&mut self) {
        self.clear_transcript_selection();
        if self.delete_input_selection() {
            return;
        }
        if self.cursor_byte == 0 {
            return;
        }
        let prev = self.input[..self.cursor_byte]
            .char_indices()
            .last()
            .map(|(idx, _)| idx)
            .unwrap_or(0);
        self.input.drain(prev..self.cursor_byte);
        self.cursor_byte = prev;
        self.history_idx = None;
        self.sync_palette_selection();
    }

    fn delete_forward(&mut self) {
        self.clear_transcript_selection();
        if self.delete_input_selection() {
            return;
        }
        if self.cursor_byte >= self.input.len() {
            return;
        }
        let next = self.input[self.cursor_byte..]
            .char_indices()
            .nth(1)
            .map(|(idx, _)| self.cursor_byte + idx)
            .unwrap_or(self.input.len());
        self.input.drain(self.cursor_byte..next);
        self.history_idx = None;
        self.sync_palette_selection();
    }

    fn move_left_ext(&mut self, extend: bool) {
        if !extend {
            if let Some((start, _)) = self.input_selection_range() {
                self.cursor_byte = start;
                self.selection_anchor = None;
                return;
            }
        }
        self.begin_or_clear_selection(extend);
        if self.cursor_byte == 0 {
            return;
        }
        self.cursor_byte = self.input[..self.cursor_byte]
            .char_indices()
            .last()
            .map(|(idx, _)| idx)
            .unwrap_or(0);
        if extend && self.selection_anchor == Some(self.cursor_byte) {
            self.selection_anchor = None;
        }
    }

    fn move_right_ext(&mut self, extend: bool) {
        if !extend {
            if let Some((_, end)) = self.input_selection_range() {
                self.cursor_byte = end;
                self.selection_anchor = None;
                return;
            }
        }
        self.begin_or_clear_selection(extend);
        if self.cursor_byte >= self.input.len() {
            return;
        }
        self.cursor_byte = self.input[self.cursor_byte..]
            .char_indices()
            .nth(1)
            .map(|(idx, _)| self.cursor_byte + idx)
            .unwrap_or(self.input.len());
        if extend && self.selection_anchor == Some(self.cursor_byte) {
            self.selection_anchor = None;
        }
    }

    fn move_word_left_ext(&mut self, extend: bool) {
        self.begin_or_clear_selection(extend);
        if self.cursor_byte == 0 {
            return;
        }
        let mut idx = self.cursor_byte;
        let before = &self.input[..idx];
        let mut iter = before.char_indices().rev().peekable();
        while let Some(&(i, ch)) = iter.peek() {
            if ch.is_whitespace() {
                idx = i;
                iter.next();
            } else {
                break;
            }
        }
        while let Some(&(i, ch)) = iter.peek() {
            if !ch.is_whitespace() {
                idx = i;
                iter.next();
            } else {
                break;
            }
        }
        self.cursor_byte = idx;
        if extend && self.selection_anchor == Some(self.cursor_byte) {
            self.selection_anchor = None;
        }
    }

    fn move_word_right_ext(&mut self, extend: bool) {
        self.begin_or_clear_selection(extend);
        if self.cursor_byte >= self.input.len() {
            return;
        }
        let after = &self.input[self.cursor_byte..];
        let mut rel = 0usize;
        let mut iter = after.char_indices().peekable();
        while let Some(&(i, ch)) = iter.peek() {
            if !ch.is_whitespace() {
                rel = i + ch.len_utf8();
                iter.next();
            } else {
                break;
            }
        }
        while let Some(&(i, ch)) = iter.peek() {
            if ch.is_whitespace() {
                rel = i + ch.len_utf8();
                iter.next();
            } else {
                break;
            }
        }
        self.cursor_byte = (self.cursor_byte + rel).min(self.input.len());
        if extend && self.selection_anchor == Some(self.cursor_byte) {
            self.selection_anchor = None;
        }
    }

    fn move_home_ext(&mut self, extend: bool) {
        self.begin_or_clear_selection(extend);
        self.cursor_byte = 0;
        if extend && self.selection_anchor == Some(self.cursor_byte) {
            self.selection_anchor = None;
        }
    }

    fn move_end_ext(&mut self, extend: bool) {
        self.begin_or_clear_selection(extend);
        self.cursor_byte = self.input.len();
        if extend && self.selection_anchor == Some(self.cursor_byte) {
            self.selection_anchor = None;
        }
    }

    fn input_byte_at_screen_pos(&self, col: u16, row: u16) -> Option<usize> {
        let r = self.last_input_inner;
        if r.width == 0 || r.height == 0 {
            return None;
        }
        let clamped_row = row.clamp(r.y, r.y + r.height.saturating_sub(1));
        let clamped_col = col.clamp(r.x, r.x + r.width);
        let visual_row = self.input_scroll as usize + (clamped_row - r.y) as usize;
        let visual_col = (clamped_col - r.x) as usize;
        let layout = layout_input(&self.input, self.cursor_byte, self.last_input_width);
        if layout.lines.is_empty() {
            return Some(0);
        }
        let line = &layout.lines[visual_row.min(layout.lines.len() - 1)];
        let slice = &self.input[line.byte_start..line.byte_end];
        let offset = slice
            .char_indices()
            .nth(visual_col)
            .map(|(idx, _)| idx)
            .unwrap_or(slice.len());
        Some(line.byte_start + offset)
    }

    fn transcript_pos_at_screen_pos(&self, col: u16, row: u16) -> Option<(usize, usize)> {
        let r = self.last_transcript_inner;
        if r.width == 0 || r.height == 0 || self.wrapped_transcript_plain.is_empty() {
            return None;
        }
        let clamped_row = row.clamp(r.y, r.y + r.height.saturating_sub(1));
        let clamped_col = col.clamp(r.x, r.x + r.width);
        let max_row = self.wrapped_transcript_plain.len() - 1;
        let visual_row = (self.scroll_offset as usize + (clamped_row - r.y) as usize).min(max_row);
        let line_len = self.wrapped_transcript_plain[visual_row].chars().count();
        let visual_col = ((clamped_col - r.x) as usize).min(line_len);
        Some((visual_row, visual_col))
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) {
        let pos = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                if self.last_input_inner.contains(pos) {
                    self.input_scroll = self.input_scroll.saturating_sub(1);
                } else {
                    self.auto_scroll = false;
                    self.scroll_offset = self.scroll_offset.saturating_sub(3);
                }
            }
            MouseEventKind::ScrollDown => {
                if self.last_input_inner.contains(pos) {
                    self.input_scroll = self.input_scroll.saturating_add(1);
                } else {
                    self.auto_scroll = false;
                    self.scroll_offset = self.scroll_offset.saturating_add(3);
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if self.last_input_inner.contains(pos) {
                    self.clear_transcript_selection();
                    self.transcript_mouse_dragging = false;
                    if let Some(byte) = self.input_byte_at_screen_pos(mouse.column, mouse.row) {
                        self.cursor_byte = byte;
                        self.selection_anchor = Some(byte);
                        self.input_mouse_dragging = true;
                    }
                } else if self.last_transcript_inner.contains(pos) {
                    self.clear_input_selection();
                    self.input_mouse_dragging = false;
                    if let Some(tpos) = self.transcript_pos_at_screen_pos(mouse.column, mouse.row) {
                        self.transcript_selection = Some((tpos, tpos));
                        self.transcript_mouse_dragging = true;
                    }
                } else {
                    self.clear_selection();
                    self.input_mouse_dragging = false;
                    self.transcript_mouse_dragging = false;
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if self.input_mouse_dragging {
                    if let Some(byte) = self.input_byte_at_screen_pos(mouse.column, mouse.row) {
                        self.cursor_byte = byte;
                    }
                } else if self.transcript_mouse_dragging {
                    if let Some(tpos) = self.transcript_pos_at_screen_pos(mouse.column, mouse.row) {
                        if let Some((anchor, _)) = self.transcript_selection {
                            self.transcript_selection = Some((anchor, tpos));
                        }
                    }
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                if self.input_mouse_dragging {
                    self.input_mouse_dragging = false;
                    if self.selection_anchor == Some(self.cursor_byte) {
                        self.selection_anchor = None;
                    }
                }
                if self.transcript_mouse_dragging {
                    self.transcript_mouse_dragging = false;
                    if let Some((a, b)) = self.transcript_selection {
                        if a == b {
                            self.transcript_selection = None;
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn history_prev(&mut self) {
        if self.input_history.is_empty() {
            return;
        }
        let next_idx = match self.history_idx {
            None => self.input_history.len() - 1,
            Some(0) => 0,
            Some(i) => i - 1,
        };
        self.history_idx = Some(next_idx);
        self.input = self.input_history[next_idx].clone();
        self.cursor_byte = self.input.len();
        self.selection_anchor = None;
        self.input_scroll = 0;
        self.palette_dismissed = true;
    }

    fn history_next(&mut self) {
        let Some(idx) = self.history_idx else {
            return;
        };
        if idx + 1 >= self.input_history.len() {
            self.history_idx = None;
            self.input.clear();
            self.cursor_byte = 0;
        } else {
            let next_idx = idx + 1;
            self.history_idx = Some(next_idx);
            self.input = self.input_history[next_idx].clone();
            self.cursor_byte = self.input.len();
        }
        self.selection_anchor = None;
        self.input_scroll = 0;
        self.palette_dismissed = true;
    }

    fn take_input(&mut self) -> String {
        let text = std::mem::take(&mut self.input);
        self.cursor_byte = 0;
        self.selection_anchor = None;
        self.input_scroll = 0;
        self.history_idx = None;
        self.palette_idx = 0;
        self.palette_dismissed = false;
        let trimmed = text.trim().to_string();
        if !trimmed.is_empty()
            && self.input_history.last().map(String::as_str) != Some(trimmed.as_str())
        {
            self.input_history.push(trimmed.clone());
        }
        trimmed
    }

    fn render_lines(&self) -> Vec<Line<'static>> {
        let mut lines = Vec::new();
        for entry in &self.entries {
            match &entry.kind {
                EntryKind::User => {
                    lines.push(Line::from(Span::styled(
                        "You",
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD),
                    )));
                    for l in entry.text.lines() {
                        lines.push(Line::from(format!("  {l}")));
                    }
                }
                EntryKind::Assistant { meta } => {
                    let mut header_spans = vec![Span::styled(
                        "codebox-rig ",
                        Style::default()
                            .fg(Color::Green)
                            .add_modifier(Modifier::BOLD),
                    )];
                    header_spans.extend(render_assistant_meta_spans(meta));
                    lines.push(Line::from(header_spans));
                    for l in entry.text.lines() {
                        lines.push(Line::from(format!("  {l}")));
                    }
                }
                EntryKind::System => {
                    lines.push(Line::from(Span::styled(
                        "System",
                        Style::default()
                            .fg(Color::Yellow)
                            .add_modifier(Modifier::BOLD),
                    )));
                    for l in entry.text.lines() {
                        lines.push(Line::from(Span::styled(
                            format!("  {l}"),
                            Style::default().fg(Color::Gray),
                        )));
                    }
                }
                EntryKind::Error => {
                    lines.push(Line::from(Span::styled(
                        "Error",
                        Style::default()
                            .fg(Color::Red)
                            .add_modifier(Modifier::BOLD),
                    )));
                    for l in entry.text.lines() {
                        lines.push(Line::from(Span::styled(
                            format!("  {l}"),
                            Style::default().fg(Color::LightRed),
                        )));
                    }
                }
            }
            lines.push(Line::from(""));
        }
        lines
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InputVisualLine {
    byte_start: usize,
    byte_end: usize,
    width: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InputLayout {
    lines: Vec<InputVisualLine>,
    cursor_row: usize,
    cursor_col: usize,
}

fn input_box_visible_lines(total_visual_lines: usize, terminal_height: u16) -> u16 {
    // Reserve rows for header (4), min transcript (5), input borders (2), footer (1) = 12.
    let available = terminal_height.saturating_sub(12).max(1) as usize;
    let max_visible = ((terminal_height as usize * 2) / 5)
        .clamp(1, 12)
        .min(available);
    total_visual_lines.clamp(1, max_visible) as u16
}

fn layout_input(input: &str, cursor_byte: usize, inner_width: usize) -> InputLayout {
    let width = inner_width.max(1);
    let cursor_byte = cursor_byte.min(input.len());
    let mut lines: Vec<InputVisualLine> = Vec::new();

    let mut logical_start = 0usize;
    loop {
        let logical_end = input[logical_start..]
            .find('\n')
            .map(|rel| logical_start + rel)
            .unwrap_or(input.len());
        let slice = &input[logical_start..logical_end];

        if slice.is_empty() {
            lines.push(InputVisualLine {
                byte_start: logical_start,
                byte_end: logical_start,
                width: 0,
            });
        } else {
            let mut seg_start = logical_start;
            while seg_start < logical_end {
                let rem = &input[seg_start..logical_end];
                let mut count = 0usize;
                let mut break_byte = logical_end;
                let mut last_ws_end: Option<(usize, usize)> = None;
                let mut exceeded = false;

                for (rel_idx, ch) in rem.char_indices() {
                    if count == width {
                        break_byte = seg_start + rel_idx;
                        exceeded = true;
                        break;
                    }
                    count += 1;
                    if ch.is_whitespace() {
                        last_ws_end = Some((seg_start + rel_idx + ch.len_utf8(), count));
                    }
                }

                if !exceeded {
                    lines.push(InputVisualLine {
                        byte_start: seg_start,
                        byte_end: logical_end,
                        width: count,
                    });
                    if count == width && logical_end == input.len() {
                        lines.push(InputVisualLine {
                            byte_start: logical_end,
                            byte_end: logical_end,
                            width: 0,
                        });
                    }
                    break;
                }

                let (seg_end, seg_width) = match last_ws_end {
                    Some((ws_end, ws_width)) if ws_end > seg_start => (ws_end, ws_width),
                    _ => (break_byte, width),
                };
                lines.push(InputVisualLine {
                    byte_start: seg_start,
                    byte_end: seg_end,
                    width: seg_width,
                });
                seg_start = seg_end;
            }
        }

        if logical_end >= input.len() {
            break;
        }
        logical_start = logical_end + 1;
    }

    let mut cursor_row = lines.len().saturating_sub(1);
    let mut cursor_col = lines.last().map(|l| l.width).unwrap_or(0);
    for (idx, line) in lines.iter().enumerate() {
        if cursor_byte >= line.byte_start && cursor_byte < line.byte_end {
            cursor_row = idx;
            cursor_col = input[line.byte_start..cursor_byte].chars().count();
            break;
        }
        if cursor_byte == line.byte_end {
            let next_starts_here = lines
                .get(idx + 1)
                .is_some_and(|next| next.byte_start == cursor_byte);
            if !next_starts_here {
                cursor_row = idx;
                cursor_col = line.width;
                break;
            }
        }
    }

    InputLayout {
        lines,
        cursor_row,
        cursor_col,
    }
}

fn wrap_styled_lines(lines: &[Line<'static>], width: usize) -> (Vec<Line<'static>>, Vec<String>) {
    let w = width.max(1);
    let mut wrapped_lines = Vec::new();
    let mut plain_lines = Vec::new();

    for line in lines {
        let mut flat: Vec<(char, Style)> = Vec::new();
        for span in &line.spans {
            let style = span.style;
            for ch in span.content.chars() {
                flat.push((ch, style));
            }
        }
        if flat.is_empty() {
            wrapped_lines.push(Line::from(""));
            plain_lines.push(String::new());
            continue;
        }
        for chunk in flat.chunks(w) {
            let mut spans: Vec<Span<'static>> = Vec::new();
            let mut plain = String::with_capacity(chunk.len());
            let mut cur_style = chunk[0].1;
            let mut cur_text = String::new();
            for &(ch, style) in chunk {
                plain.push(ch);
                if style == cur_style {
                    cur_text.push(ch);
                } else {
                    spans.push(Span::styled(std::mem::take(&mut cur_text), cur_style));
                    cur_style = style;
                    cur_text.push(ch);
                }
            }
            if !cur_text.is_empty() {
                spans.push(Span::styled(cur_text, cur_style));
            }
            wrapped_lines.push(Line::from(spans));
            plain_lines.push(plain);
        }
    }

    (wrapped_lines, plain_lines)
}

fn highlight_styled_line(line: &Line<'static>, sel_start: usize, sel_end: usize) -> Line<'static> {
    if sel_start >= sel_end {
        return line.clone();
    }
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut col = 0usize;
    for span in &line.spans {
        let orig_style = span.style;
        let mut cur_buf = String::new();
        let mut cur_selected = false;
        let mut first = true;
        for ch in span.content.chars() {
            let is_sel = col >= sel_start && col < sel_end;
            if first {
                cur_selected = is_sel;
                first = false;
            } else if is_sel != cur_selected {
                let st = if cur_selected {
                    SELECTION_STYLE
                } else {
                    orig_style
                };
                spans.push(Span::styled(std::mem::take(&mut cur_buf), st));
                cur_selected = is_sel;
            }
            cur_buf.push(ch);
            col += 1;
        }
        if !cur_buf.is_empty() {
            let st = if cur_selected {
                SELECTION_STYLE
            } else {
                orig_style
            };
            spans.push(Span::styled(cur_buf, st));
        }
    }
    Line::from(spans)
}

fn highlight_input_line(
    slice: &str,
    line_byte_start: usize,
    sel: Option<(usize, usize)>,
) -> Line<'static> {
    let line_byte_end = line_byte_start + slice.len();
    let Some((sel_start, sel_end)) = sel else {
        return Line::from(slice.to_string());
    };
    let ov_start = sel_start.max(line_byte_start);
    let ov_end = sel_end.min(line_byte_end);
    if ov_start >= ov_end {
        return Line::from(slice.to_string());
    }
    let rel_start = ov_start - line_byte_start;
    let rel_end = ov_end - line_byte_start;
    let mut spans = Vec::new();
    if rel_start > 0 {
        spans.push(Span::raw(slice[..rel_start].to_string()));
    }
    spans.push(Span::styled(
        slice[rel_start..rel_end].to_string(),
        SELECTION_STYLE,
    ));
    if rel_end < slice.len() {
        spans.push(Span::raw(slice[rel_end..].to_string()));
    }
    Line::from(spans)
}

fn draw_ui(frame: &mut Frame, app: &mut AppState) {
    let area = frame.area();
    let input_inner_width = area.width.saturating_sub(2).max(1) as usize;
    app.last_input_width = input_inner_width;
    let input_layout = layout_input(&app.input, app.cursor_byte, input_inner_width);
    let visible_input_lines = input_box_visible_lines(input_layout.lines.len(), area.height);
    let input_height = visible_input_lines + 2;

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4),
            Constraint::Min(5),
            Constraint::Length(input_height),
            Constraint::Length(1),
        ])
        .split(area);

    app.last_transcript_inner = Rect::new(
        chunks[1].x + 1,
        chunks[1].y + 1,
        chunks[1].width.saturating_sub(3),
        chunks[1].height.saturating_sub(2),
    );
    app.last_input_inner = Rect::new(
        chunks[2].x + 1,
        chunks[2].y + 1,
        chunks[2].width.saturating_sub(2),
        chunks[2].height.saturating_sub(2),
    );

    // 1. Header / status bar (row 1: session info; row 2: always-visible token & context counter)
    let model_display = if app.model.trim().is_empty() {
        "default"
    } else {
        app.model.as_str()
    };
    let bridge_badge = if app.provider == "bridge"
        || app.provider == "desktop-bridge"
        || app.provider == "http-bridge"
    {
        format!(
            " | nudge: {}",
            if app.bridge_nudge_enabled { "on" } else { "off" }
        )
    } else {
        String::new()
    };
    let header_info_line = Line::from(Span::styled(
        format!(
            " codebox-rig | dir: {} | perm: {} | {} ({}){} | guard: {} | files: {}",
            app.project_name,
            app.permission_mode,
            app.provider,
            model_display,
            bridge_badge,
            app.guardrail_interventions,
            app.touched_files,
        ),
        Style::default().fg(Color::White),
    ));
    let header_inner_width = chunks[0].width.saturating_sub(2) as usize;
    let token_context_line = build_token_context_header_line(
        app.session_prompt_tokens,
        app.session_completion_tokens,
        app.context_tokens,
        app.context_window,
        app.tokens_estimated,
        header_inner_width,
    );
    let header = Paragraph::new(vec![header_info_line, token_context_line]).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Blue))
            .title(" Harness Status "),
    );
    frame.render_widget(header, chunks[0]);

    // 2. Transcript pane (pre-wrapped for 1:1 mouse selection & copy fidelity)
    let raw_transcript_lines = app.render_lines();
    let inner_width = chunks[1].width.saturating_sub(3).max(1) as usize;
    let inner_height = chunks[1].height.saturating_sub(2) as usize;

    let (mut wrapped_lines, wrapped_plain) = wrap_styled_lines(&raw_transcript_lines, inner_width);
    let wrapped_total = wrapped_lines.len();
    app.wrapped_transcript_plain = wrapped_plain;

    if let Some(((sr, sc), (er, ec))) = app.normalized_transcript_selection() {
        let max_row = wrapped_lines.len().saturating_sub(1);
        let sr = sr.min(max_row);
        let er = er.min(max_row);
        for row in sr..=er {
            let line_len = app.wrapped_transcript_plain[row].chars().count();
            let from = if row == sr { sc.min(line_len) } else { 0 };
            let to = if row == er {
                ec.min(line_len)
            } else {
                line_len
            };
            if from < to {
                wrapped_lines[row] = highlight_styled_line(&wrapped_lines[row], from, to);
            }
        }
    }

    let max_scroll = wrapped_total.saturating_sub(inner_height) as u16;
    if app.auto_scroll {
        app.scroll_offset = max_scroll;
    } else if app.scroll_offset > max_scroll {
        app.scroll_offset = max_scroll;
    }

    let transcript_title = if let Some(label) = &app.busy_label {
        let spin = SPINNER[app.spinner_idx % SPINNER.len()];
        let secs = app
            .busy_since
            .map(|t| t.elapsed().as_secs_f32())
            .unwrap_or(0.0);
        format!(" Transcript  {spin} {label} ({secs:.1}s) [Esc to cancel] ")
    } else if app.normalized_transcript_selection().is_some() {
        " Transcript [Selection: Ctrl+C copy | Esc clear] ".to_string()
    } else {
        " Transcript ".to_string()
    };

    let transcript = Paragraph::new(wrapped_lines)
        .scroll((app.scroll_offset, 0))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(if app.busy_label.is_some() {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default().fg(Color::DarkGray)
                })
                .title(transcript_title),
        );
    frame.render_widget(transcript, chunks[1]);

    let mut sb_state = ScrollbarState::new(max_scroll as usize + 1)
        .position(app.scroll_offset as usize);
    let scrollbar = Scrollbar::new(ScrollbarOrientation::VerticalRight);
    frame.render_stateful_widget(scrollbar, chunks[1], &mut sb_state);

    // 2b. Floating context-aware completion palette anchored directly above the input box
    let menu = app.active_completions();
    if !menu.items.is_empty() && chunks[1].height >= 4 {
        let visible_rows = menu.items.len().min(10);
        let popup_height = (visible_rows as u16 + 2).min(chunks[1].height);
        let popup_y = chunks[2].y.saturating_sub(popup_height);
        let popup_rect = Rect::new(chunks[1].x, popup_y, chunks[1].width, popup_height);

        let selected = app.palette_idx.min(menu.items.len() - 1);
        let window_start = if selected >= visible_rows {
            selected + 1 - visible_rows
        } else {
            0
        };

        let col_width = menu
            .items
            .iter()
            .map(|item| item.display_label.chars().count())
            .max()
            .unwrap_or(16)
            .clamp(16, 36);

        let mut popup_lines = Vec::with_capacity(visible_rows);
        for (offset, item) in menu
            .items
            .iter()
            .skip(window_start)
            .take(visible_rows)
            .enumerate()
        {
            let is_sel = window_start + offset == selected;
            let marker = if is_sel { "▸ " } else { "  " };
            let cmd_style = if is_sel {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::White)
            };
            let desc_style = if is_sel {
                Style::default().fg(Color::Gray)
            } else {
                Style::default().fg(Color::DarkGray)
            };
            popup_lines.push(Line::from(vec![
                Span::styled(
                    format!("{marker}{:<width$} ", item.display_label, width = col_width),
                    cmd_style,
                ),
                Span::styled(item.description.clone(), desc_style),
            ]));
        }

        let count_hint = if menu.items.len() > visible_rows {
            format!(" ({}/{})", selected + 1, menu.items.len())
        } else {
            String::new()
        };
        let popup_title = format!(
            "{}{count_hint} (↑/↓ select | Tab fill | Enter select/run | Esc close) ",
            menu.title.trim_end()
        );

        frame.render_widget(Clear, popup_rect);
        let popup = Paragraph::new(popup_lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan))
                .title(popup_title),
        );
        frame.render_widget(popup, popup_rect);
    }

    // 3. Input box (auto-expands for soft-wrapped & multi-line prompts, highlights selection)
    let total_input_lines = input_layout.lines.len();
    let visible_rows = visible_input_lines as usize;
    let max_input_scroll = total_input_lines.saturating_sub(visible_rows);
    let mut input_scroll = (app.input_scroll as usize).min(max_input_scroll);
    if input_layout.cursor_row < input_scroll {
        input_scroll = input_layout.cursor_row;
    } else if input_layout.cursor_row >= input_scroll + visible_rows {
        input_scroll = input_layout.cursor_row + 1 - visible_rows;
    }
    app.input_scroll = input_scroll as u16;

    let line_badge = if total_input_lines > visible_rows {
        format!(" [{}/{}]", input_layout.cursor_row + 1, total_input_lines)
    } else {
        String::new()
    };
    let input_sel = app.input_selection_range();
    let input_title = if app.busy_label.is_some() {
        format!(" Input{line_badge} (busy — press Esc to cancel) ")
    } else if let Some((s, e)) = input_sel {
        let sel_chars = app.input[s..e].chars().count();
        format!(
            " Input{line_badge} [selected {sel_chars} chars: Ctrl+C copy | Ctrl+X cut | Backspace del] "
        )
    } else {
        format!(" Input{line_badge} (/ or Tab: commands | Enter: send | Alt+Enter / Ctrl+J: newline) ")
    };
    let rendered_input_lines: Vec<Line<'static>> = input_layout
        .lines
        .iter()
        .map(|l| highlight_input_line(&app.input[l.byte_start..l.byte_end], l.byte_start, input_sel))
        .collect();
    let input_widget = Paragraph::new(rendered_input_lines)
        .scroll((app.input_scroll, 0))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan))
                .title(input_title),
        );
    frame.render_widget(input_widget, chunks[2]);

    if total_input_lines > visible_rows {
        let mut input_sb_state =
            ScrollbarState::new(max_input_scroll + 1).position(input_scroll);
        let input_sb = Scrollbar::new(ScrollbarOrientation::VerticalRight);
        frame.render_stateful_widget(input_sb, chunks[2], &mut input_sb_state);
    }

    // Position terminal cursor inside input box (accounts for soft-wrap and scroll)
    let max_x = chunks[2].x + chunks[2].width.saturating_sub(2);
    let max_y = chunks[2].y + chunks[2].height.saturating_sub(2);
    let cursor_x = (chunks[2].x + 1 + input_layout.cursor_col as u16).min(max_x);
    let cursor_y =
        (chunks[2].y + 1 + input_layout.cursor_row.saturating_sub(input_scroll) as u16).min(max_y);
    frame.set_cursor_position(Position::new(cursor_x, cursor_y));

    // 4. Footer keybind hints (or transient clipboard status)
    let footer = if let Some(notice) = app.active_clipboard_notice() {
        Paragraph::new(format!(" {notice}"))
            .style(Style::default().fg(Color::Green).add_modifier(Modifier::BOLD))
    } else {
        Paragraph::new(
            " / or Tab: cmds | Shift+Arrows/Drag: select | Ctrl+A/C/X/V: all/copy/cut/paste | PgUp/PgDn: scroll | Ctrl+G: gates | Ctrl+C: quit",
        )
        .style(Style::default().fg(Color::DarkGray))
    };
    frame.render_widget(footer, chunks[3]);
}

pub async fn run_tui(
    session: InteractiveSession,
    project_dir: PathBuf,
    restored: Option<Transcript>,
) -> Result<TuiExit> {
    let provider = session.config().provider.provider.clone();
    let model = session.config().provider.model.clone();
    let initial_perm = session.permission_mode().as_str().to_string();
    let initial_nudge = session.bridge_settings().nudge_enabled;
    let log_status = if let Some(p) = session.trace_out() {
        let store = SessionStore::from_env();
        if let Some(dbx) = store.config().dropbox_sessions_dir() {
            format!("Session logging: ON (staging {} -> Dropbox {})", p.display(), dbx.display())
        } else {
            format!("Session logging: ON (staging {} -> bounded local archive)", p.display())
        }
    } else {
        "Session logging: OFF (--no-session-log)".to_string()
    };
    let mut app = AppState::new(project_dir.clone(), provider, model);
    app.permission_mode = initial_perm;
    app.bridge_nudge_enabled = initial_nudge;
    app.prompts_completed = session.prompts_completed;
    app.guardrail_interventions = session.total_guardrail_interventions;
    app.touched_files = session.touched_files.len();
    app.session_prompt_tokens = session.total_prompt_tokens;
    app.session_completion_tokens = session.total_completion_tokens;
    app.context_tokens = session.context_tokens;
    app.context_window = session.context_window_tokens();
    app.tokens_estimated = session.tokens_estimated;
    match restored {
        Some(transcript) => {
            app.entries = transcript.entries;
            app.input_history = transcript.input_history;
            app.push_entry(
                EntryKind::System,
                format!(
                    "Reopened on the rebuilt codebox-rig; conversation kept ({} messages).",
                    session.history_len()
                ),
            );
        }
        None => app.push_entry(EntryKind::System, log_status),
    }
    if RigBuild::locate().is_some_and(|build| build.is_stale()) {
        app.push_entry(
            EntryKind::Error,
            "This codebox-rig build is older than its source. Type /restart to rebuild and reopen it.",
        );
    }
    let session = Arc::new(Mutex::new(session));

    let _guard = TerminalGuard;
    let mut terminal = TerminalGuard::enter()?;

    let (tx, mut rx) = mpsc::unbounded_channel::<WorkerEvent>();
    let mut active_task: Option<JoinHandle<()>> = None;

    while app.loop_state == LoopState::Running {
        while let Ok(ev) = rx.try_recv() {
            active_task = None;
            app.busy_label = None;
            app.busy_since = None;
            match ev {
                WorkerEvent::TurnComplete(Ok(out)) => {
                    app.last_mode = format!("{:?}", out.policy.profile.mode);
                    app.permission_mode = out.policy.permission_mode.as_str().to_string();
                    if out.project_dir != app.project_dir {
                        app.project_dir = out.project_dir.clone();
                        app.project_name = app
                            .project_dir
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| app.project_dir.display().to_string());
                    }
                    app.prompts_completed += 1;
                    app.guardrail_interventions += out.guardrail_interventions;
                    {
                        let s = session.lock().await;
                        app.touched_files = s.touched_files.len();
                        app.session_prompt_tokens = s.total_prompt_tokens;
                        app.session_completion_tokens = s.total_completion_tokens;
                        app.context_tokens = s.context_tokens;
                        app.context_window = s.context_window_tokens();
                        app.tokens_estimated = s.tokens_estimated;
                    }
                    let turn_tokens = out.prompt_tokens + out.completion_tokens;
                    let tok_prefix = if out.tokens_estimated && turn_tokens > 0 {
                        "~"
                    } else {
                        ""
                    };
                    let ctx_prefix = if app.tokens_estimated && app.context_tokens > 0 {
                        "~"
                    } else {
                        ""
                    };
                    let ctx_pct = if app.context_window > 0 {
                        ((app.context_tokens as f64 / app.context_window as f64) * 100.0).round()
                            as u64
                    } else {
                        0
                    };
                    let meta = format!(
                        "[perm={} turns={} tok={tok_prefix}{} ctx={ctx_prefix}{}/{} ({ctx_pct}%) guardrails={} touched={}]",
                        out.policy.permission_mode.as_str(),
                        out.turns_executed,
                        format_compact_tokens(turn_tokens),
                        format_compact_tokens(app.context_tokens),
                        format_compact_tokens(app.context_window),
                        out.guardrail_interventions,
                        out.touched_files.len()
                    );
                    app.push_entry(EntryKind::Assistant { meta }, out.response);
                }
                WorkerEvent::TurnComplete(Err(err)) => {
                    app.push_entry(EntryKind::Error, err);
                }
                WorkerEvent::GatesComplete(Ok(report)) => {
                    app.push_entry(EntryKind::System, report);
                }
                WorkerEvent::GatesComplete(Err(err)) => {
                    app.push_entry(EntryKind::Error, err);
                }
                WorkerEvent::RestartBuilt(Ok(())) => {
                    app.loop_state = LoopState::Restart;
                }
                WorkerEvent::RestartBuilt(Err(err)) => {
                    app.push_entry(EntryKind::Error, err);
                }
            }
        }

        if app.busy_label.is_some() {
            app.spinner_idx = app.spinner_idx.wrapping_add(1);
        }

        terminal.draw(|f| draw_ui(f, &mut app))?;

        if event::poll(Duration::from_millis(60))? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    handle_key(key, &mut app, &session, &tx, &mut active_task).await;
                }
                Event::Paste(text) => {
                    let count = text.chars().count();
                    app.insert_str(&text);
                    if count > 0 {
                        app.set_clipboard_notice(format!("Pasted {count} chars"));
                    }
                }
                Event::Mouse(m) => {
                    app.handle_mouse(m);
                }
                _ => {}
            }
        }
    }

    if let Some(handle) = active_task.take() {
        handle.abort();
    }
    let session = session.lock().await;
    match app.loop_state {
        LoopState::Restart => {
            let state = RestartState {
                session: session.snapshot(),
                transcript: Transcript {
                    entries: app.entries,
                    input_history: app.input_history,
                },
            };
            Ok(TuiExit::Restart(state.save()?))
        }
        LoopState::Running | LoopState::Quit => Ok(TuiExit::Quit(session.build_metadata())),
    }
}

fn copy_active_selection(app: &mut AppState) -> bool {
    let Some(text) = app.selected_text() else {
        return false;
    };
    let chars = text.chars().count();
    match copy_to_clipboard(&text) {
        Ok(()) => app.set_clipboard_notice(format!("Copied {chars} chars")),
        Err(err) => app.set_clipboard_notice(format!("Copy failed: {err}")),
    }
    true
}

fn cut_active_selection(app: &mut AppState) -> bool {
    let Some(text) = app.cut_input_selection() else {
        return false;
    };
    let chars = text.chars().count();
    match copy_to_clipboard(&text) {
        Ok(()) => app.set_clipboard_notice(format!("Cut {chars} chars")),
        Err(err) => app.set_clipboard_notice(format!("Cut (clipboard error): {err}")),
    }
    true
}

fn paste_clipboard_into_input(app: &mut AppState) {
    match paste_from_clipboard() {
        Ok(text) if !text.is_empty() => {
            let chars = text.chars().count();
            app.insert_str(&text);
            app.set_clipboard_notice(format!("Pasted {chars} chars"));
        }
        Ok(_) => app.set_clipboard_notice("Clipboard is empty"),
        Err(err) => app.set_clipboard_notice(format!("Paste failed: {err}")),
    }
}

async fn handle_key(
    key: KeyEvent,
    app: &mut AppState,
    session: &Arc<Mutex<InteractiveSession>>,
    tx: &mpsc::UnboundedSender<WorkerEvent>,
    active_task: &mut Option<JoinHandle<()>>,
) {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let super_mod = key.modifiers.contains(KeyModifiers::SUPER);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

    // Super (Cmd on macOS when terminal forwards it) / Alt copy-paste-cut-selectAll shortcuts
    if super_mod {
        match key.code {
            KeyCode::Char('a' | 'A') => {
                app.select_all_input();
                return;
            }
            KeyCode::Char('c' | 'C') => {
                copy_active_selection(app);
                return;
            }
            KeyCode::Char('x' | 'X') => {
                cut_active_selection(app);
                return;
            }
            KeyCode::Char('v' | 'V') => {
                paste_clipboard_into_input(app);
                return;
            }
            _ => {}
        }
    }

    if alt && !ctrl {
        match key.code {
            KeyCode::Char('c' | 'C') => {
                copy_active_selection(app);
                return;
            }
            KeyCode::Char('x' | 'X') => {
                cut_active_selection(app);
                return;
            }
            KeyCode::Char('v' | 'V') => {
                paste_clipboard_into_input(app);
                return;
            }
            _ => {}
        }
    }

    // Global Control shortcuts
    if ctrl {
        match key.code {
            KeyCode::Char('c' | 'C') => {
                if shift {
                    copy_active_selection(app);
                    return;
                }
                if copy_active_selection(app) {
                    return;
                }
                app.loop_state = LoopState::Quit;
                return;
            }
            KeyCode::Char('a' | 'A') => {
                app.select_all_input();
                return;
            }
            KeyCode::Char('x' | 'X') => {
                cut_active_selection(app);
                return;
            }
            KeyCode::Char('v' | 'V') => {
                paste_clipboard_into_input(app);
                return;
            }
            KeyCode::Char('d') if app.input.is_empty() => {
                app.loop_state = LoopState::Quit;
                return;
            }
            KeyCode::Char('j') => {
                app.insert_char('\n');
                return;
            }
            KeyCode::Char('g') => {
                if active_task.is_none() {
                    spawn_gates(app, tx, active_task);
                }
                return;
            }
            KeyCode::Char('l') => {
                app.entries.clear();
                app.clear_transcript_selection();
                app.push_entry(
                    EntryKind::System,
                    "Transcript cleared (history retained; use /clear to reset history).",
                );
                return;
            }
            _ => {}
        }
    }

    match key.code {
        KeyCode::Esc => {
            if let Some(handle) = active_task.take() {
                handle.abort();
                app.busy_label = None;
                app.busy_since = None;
                app.push_entry(EntryKind::System, "Cancelled active turn.");
            } else if app.has_selection() {
                app.clear_selection();
            } else if !app.active_completions().items.is_empty() {
                app.palette_dismissed = true;
            }
        }
        KeyCode::Tab => {
            app.palette_autocomplete();
        }
        KeyCode::PageUp => {
            app.auto_scroll = false;
            app.scroll_offset = app.scroll_offset.saturating_sub(10);
        }
        KeyCode::PageDown => {
            app.auto_scroll = false;
            app.scroll_offset = app.scroll_offset.saturating_add(10);
        }
        KeyCode::End if ctrl => {
            app.auto_scroll = true;
        }
        KeyCode::Home if ctrl => {
            app.auto_scroll = false;
            app.scroll_offset = 0;
        }
        KeyCode::Enter => {
            if alt || shift {
                app.insert_char('\n');
                return;
            }
            if active_task.is_some() {
                return;
            }
            let menu = app.active_completions();
            if !menu.items.is_empty() {
                let chosen = &menu.items[app.palette_idx.min(menu.items.len() - 1)];
                if !chosen.runnable {
                    app.input = chosen.insert_text.clone();
                    app.cursor_byte = app.input.len();
                    app.selection_anchor = None;
                    app.palette_idx = 0;
                    app.palette_dismissed = false;
                    return;
                }
                app.input = chosen.insert_text.clone();
                app.cursor_byte = app.input.len();
                app.selection_anchor = None;
            }
            let prompt = app.take_input();
            if prompt.is_empty() {
                return;
            }
            submit_prompt(prompt, app, session, tx, active_task).await;
        }
        KeyCode::Backspace => app.backspace(),
        KeyCode::Delete => app.delete_forward(),
        KeyCode::Left => {
            if alt || ctrl {
                app.move_word_left_ext(shift);
            } else {
                app.move_left_ext(shift);
            }
        }
        KeyCode::Right => {
            if alt || ctrl {
                app.move_word_right_ext(shift);
            } else {
                app.move_right_ext(shift);
            }
        }
        KeyCode::Home => app.move_home_ext(shift),
        KeyCode::End => app.move_end_ext(shift),
        KeyCode::Up => {
            if shift {
                if app.input.is_empty() {
                    app.auto_scroll = false;
                    app.scroll_offset = app.scroll_offset.saturating_sub(3);
                } else {
                    app.move_up_ext(true);
                }
            } else if !app.palette_prev() && !app.move_up() {
                app.history_prev();
            }
        }
        KeyCode::Down => {
            if shift {
                if app.input.is_empty() {
                    app.auto_scroll = false;
                    app.scroll_offset = app.scroll_offset.saturating_add(3);
                } else {
                    app.move_down_ext(true);
                }
            } else if !app.palette_next() && !app.move_down() {
                app.history_next();
            }
        }
        KeyCode::Char(c) => app.insert_char(c),
        _ => {}
    }
}

fn spawn_gates(
    app: &mut AppState,
    tx: &mpsc::UnboundedSender<WorkerEvent>,
    active_task: &mut Option<JoinHandle<()>>,
) {
    let dir = app.project_dir.clone();
    let tx = tx.clone();
    app.busy_label = Some("Running native-cxx gates".to_string());
    app.busy_since = Some(Instant::now());
    *active_task = Some(tokio::spawn(async move {
        let touched = TouchedLinesMap::new();
        let res = NativeCxxBackend::new(&dir)
            .verify_build_and_gates(&dir, &touched)
            .await
            .map_err(|e| format!("{e:#}"))
            .and_then(|r| serde_json::to_string_pretty(&r).map_err(|e| e.to_string()));
        let _ = tx.send(WorkerEvent::GatesComplete(res));
    }));
}

fn spawn_restart_build(
    app: &mut AppState,
    tx: &mpsc::UnboundedSender<WorkerEvent>,
    active_task: &mut Option<JoinHandle<()>>,
) {
    let Some(build) = RigBuild::locate() else {
        app.push_entry(
            EntryKind::System,
            "This binary is not in its source tree's target folder; reopening it without a rebuild.",
        );
        app.loop_state = LoopState::Restart;
        return;
    };
    let tx = tx.clone();
    app.busy_label = Some("Rebuilding codebox-rig".to_string());
    app.busy_since = Some(Instant::now());
    *active_task = Some(tokio::spawn(async move {
        let _ = tx.send(WorkerEvent::RestartBuilt(build.run().await));
    }));
}

async fn handle_bridge_command(
    rest: &str,
    app: &mut AppState,
    session: &Arc<Mutex<InteractiveSession>>,
) {
    let trimmed = rest.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("status") {
        let s = session.lock().await;
        let bs = s.bridge_settings();
        let dir = bs.resolve_bridge_dir(s.project_dir());
        let req_path = dir.join("request.json");
        let resp_path = dir.join("response.json");
        let pending = if req_path.is_file() { "yes" } else { "no" };
        let cmd_str = bs.nudge_cmd.as_deref().unwrap_or("(none)");
        app.push_entry(
            EntryKind::System,
            format!(
                "Bridge status:\n  port: {} (/turn/next)\n  request_file: {} (pending={pending})\n  response_file: {}\n  nudge: {} | delay: {}ms | cmd: {cmd_str}\n  timeout: {}s",
                bs.port,
                req_path.display(),
                resp_path.display(),
                if bs.nudge_enabled { "on" } else { "off" },
                bs.nudge_delay_ms,
                bs.timeout_secs,
            ),
        );
        return;
    }

    if let Some(sub) = trimmed.strip_prefix("nudge") {
        let arg = sub.trim();
        if arg.is_empty() || arg.eq_ignore_ascii_case("status") {
            let s = session.lock().await;
            let bs = s.bridge_settings();
            app.push_entry(
                EntryKind::System,
                format!(
                    "Bridge nudge: {} | delay={}ms | cmd={}",
                    if bs.nudge_enabled { "on" } else { "off" },
                    bs.nudge_delay_ms,
                    bs.nudge_cmd.as_deref().unwrap_or("(none)")
                ),
            );
            return;
        }
        if arg.eq_ignore_ascii_case("off") {
            session.lock().await.bridge_settings_mut().nudge_enabled = false;
            app.bridge_nudge_enabled = false;
            app.push_entry(EntryKind::System, "Bridge nudge disabled.");
            return;
        }
        if arg.eq_ignore_ascii_case("notify") {
            let mut s = session.lock().await;
            let bs = s.bridge_settings_mut();
            bs.nudge_cmd = Some(DEFAULT_MACOS_NOTIFY_CMD.to_string());
            bs.nudge_enabled = true;
            app.bridge_nudge_enabled = true;
            app.push_entry(
                EntryKind::System,
                "Bridge nudge enabled (macOS desktop notification).",
            );
            return;
        }
        if arg.eq_ignore_ascii_case("on") {
            let mut s = session.lock().await;
            let bs = s.bridge_settings_mut();
            if bs.nudge_cmd.is_none() {
                bs.nudge_cmd = Some(DEFAULT_MACOS_NOTIFY_CMD.to_string());
            }
            bs.nudge_enabled = true;
            let cmd_preview = bs.nudge_cmd.clone().unwrap_or_default();
            app.bridge_nudge_enabled = true;
            app.push_entry(
                EntryKind::System,
                format!("Bridge nudge enabled: {cmd_preview}"),
            );
            return;
        }
        if arg.eq_ignore_ascii_case("test") {
            let (cmd_opt, port, req_p, resp_p, model, chat_key) = {
                let s = session.lock().await;
                let bs = s.bridge_settings();
                let dir = bs.resolve_bridge_dir(s.project_dir());
                (
                    bs.nudge_cmd.clone(),
                    bs.port,
                    dir.join("request.json"),
                    dir.join("response.json"),
                    s.config().provider.model.clone(),
                    s.bridge_chat_key(),
                )
            };
            let Some(cmd_str) = cmd_opt else {
                app.push_entry(
                    EntryKind::Error,
                    "No nudge command configured. Run `/bridge nudge notify` or `/bridge nudge cmd <command>` first.",
                );
                return;
            };
            let url = format!("http://localhost:{port}");
            match run_nudge_command(&cmd_str, "test-nudge", &chat_key, &url, &req_p, &resp_p, &model).await {
                Ok(out) => app.push_entry(
                    EntryKind::System,
                    format!("Nudge test succeeded: {out}"),
                ),
                Err(err) => app.push_entry(
                    EntryKind::Error,
                    format!("Nudge test failed: {err:#}"),
                ),
            }
            return;
        }
        if let Some(cmd_rest) = arg.strip_prefix("cmd ") {
            let cmd_clean = cmd_rest.trim();
            if cmd_clean.is_empty() {
                app.push_entry(EntryKind::Error, "Usage: /bridge nudge cmd <command>");
                return;
            }
            let mut s = session.lock().await;
            let bs = s.bridge_settings_mut();
            bs.nudge_cmd = Some(cmd_clean.to_string());
            bs.nudge_enabled = true;
            app.bridge_nudge_enabled = true;
            app.push_entry(
                EntryKind::System,
                format!("Bridge nudge command set and enabled: {cmd_clean}"),
            );
            return;
        }
        app.push_entry(
            EntryKind::Error,
            "Usage: /bridge nudge <on|off|notify|cmd <command>|test>",
        );
        return;
    }

    if let Some(port_str) = trimmed.strip_prefix("port ") {
        match port_str.trim().parse::<u16>() {
            Ok(p) => {
                session.lock().await.bridge_settings_mut().port = p;
                app.push_entry(
                    EntryKind::System,
                    format!("Bridge HTTP port set to {p}."),
                );
            }
            Err(_) => app.push_entry(EntryKind::Error, "Invalid port (expected 0..65535)."),
        }
        return;
    }

    if let Some(secs_str) = trimmed.strip_prefix("timeout ") {
        match secs_str.trim().parse::<u64>() {
            Ok(v) if v > 0 => {
                session.lock().await.bridge_settings_mut().timeout_secs = v;
                app.push_entry(
                    EntryKind::System,
                    format!("Bridge per-turn timeout set to {v}s."),
                );
            }
            _ => app.push_entry(EntryKind::Error, "Invalid timeout (expected positive seconds)."),
        }
        return;
    }

    if let Some(ms_str) = trimmed.strip_prefix("delay ") {
        match ms_str.trim().parse::<u64>() {
            Ok(v) => {
                session.lock().await.bridge_settings_mut().nudge_delay_ms = v;
                app.push_entry(
                    EntryKind::System,
                    format!("Bridge nudge delay set to {v}ms."),
                );
            }
            Err(_) => app.push_entry(EntryKind::Error, "Invalid delay (expected milliseconds)."),
        }
        return;
    }

    app.push_entry(
        EntryKind::Error,
        "Unknown /bridge subcommand. Use: status | nudge <on|off|notify|cmd <command>|test> | port <n> | timeout <secs> | delay <ms>",
    );
}

async fn submit_prompt(
    prompt: String,
    app: &mut AppState,
    session: &Arc<Mutex<InteractiveSession>>,
    tx: &mpsc::UnboundedSender<WorkerEvent>,
    active_task: &mut Option<JoinHandle<()>>,
) {
    if prompt == "/bridge" || prompt.starts_with("/bridge ") {
        let rest = prompt.strip_prefix("/bridge").unwrap_or("").trim();
        handle_bridge_command(rest, app, session).await;
        return;
    }

    if let Some(rest) = prompt.strip_prefix("/cd ") {
        let target = rest.trim();
        if target.is_empty() {
            app.push_entry(EntryKind::System, "Usage: /cd <path>");
            return;
        }
        let res = session.lock().await.set_project_dir(target);
        match res {
            Ok(new_dir) => {
                app.project_dir = new_dir.clone();
                app.project_name = new_dir
                    .file_name()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_else(|| new_dir.display().to_string());
                app.push_entry(
                    EntryKind::System,
                    format!("Moved session directory to {}.", new_dir.display()),
                );
            }
            Err(e) => app.push_entry(EntryKind::Error, format!("{e}")),
        }
        return;
    }

    if let Some(rest) = prompt.strip_prefix("/mode ") {
        match rest.trim().to_lowercase().as_str() {
            "readonly" | "read_only" | "ro" => {
                session.lock().await.set_permission_mode(PermissionMode::ReadOnly);
                app.permission_mode = "read_only".to_string();
                app.push_entry(EntryKind::System, "Switched permission mode to read_only.");
            }
            "write" | "workspace_write" | "rw" => {
                session
                    .lock()
                    .await
                    .set_permission_mode(PermissionMode::WorkspaceWrite);
                app.permission_mode = "workspace_write".to_string();
                app.push_entry(
                    EntryKind::System,
                    "Switched permission mode to workspace_write.",
                );
            }
            other => app.push_entry(
                EntryKind::Error,
                format!("Unknown mode `{other}` (use `readonly` or `write`)."),
            ),
        }
        return;
    }

    if let Some(rest) = prompt.strip_prefix("/provider ") {
        let trimmed = rest.trim();
        let mut parts = trimmed.splitn(2, char::is_whitespace);
        if let Some(prov) = parts.next().filter(|s| !s.is_empty()) {
            let model = parts.next().map(str::trim).filter(|s| !s.is_empty());
            let mut s = session.lock().await;
            s.set_provider(prov, model);
            app.provider = s.config().provider.provider.clone();
            app.model = s.config().provider.model.clone();
            app.context_window = s.context_window_tokens();
            let model_label = if app.model.is_empty() {
                "default"
            } else {
                app.model.as_str()
            };
            app.push_entry(
                EntryKind::System,
                format!("Switched provider to {} ({model_label}).", app.provider),
            );
        }
        return;
    }

    if let Some(rest) = prompt.strip_prefix("/capsule ") {
        let mut parts = rest.trim().splitn(2, char::is_whitespace);
        let subject = parts.next().unwrap_or("").trim();
        let cause = parts.next().unwrap_or("").trim();
        if subject.is_empty() || cause.is_empty() {
            app.push_entry(EntryKind::Error, "Usage: /capsule <subject> <cause>");
        } else {
            let (sid, dir) = {
                let s = session.lock().await;
                (s.session_id().to_string(), s.project_dir().to_path_buf())
            };
            let store = SessionStore::from_env();
            match store.promote_to_capsule(&sid, None, subject, cause, "evolve", false, &dir) {
                Ok(path) => app.push_entry(
                    EntryKind::System,
                    format!("Promoted last prompt to failure capsule (evolve): {}", path.display()),
                ),
                Err(e) => app.push_entry(EntryKind::Error, format!("{e}")),
            }
        }
        return;
    }

    match prompt.as_str() {
        "/exit" | "/quit" => {
            app.loop_state = LoopState::Quit;
            return;
        }
        "/restart" => {
            spawn_restart_build(app, tx, active_task);
            return;
        }
        "/sessions" => {
            let store = SessionStore::from_env();
            match store.list_sessions() {
                Ok(list) if list.is_empty() => {
                    app.push_entry(EntryKind::System, "No recorded sessions yet.");
                }
                Ok(list) => {
                    let mut out = String::from("Recent recorded sessions (use `codebox-rig sessions show <id> --full` in terminal):\n");
                    for s in list.iter().take(12) {
                        out.push_str(&format!(
                            "  {} [{}] {}/{} prompts={} — {}\n",
                            s.session_id,
                            s.storage_tier,
                            s.provider,
                            s.model,
                            s.prompts_completed,
                            s.first_prompt_preview
                        ));
                    }
                    app.push_entry(EntryKind::System, out.trim_end());
                }
                Err(e) => app.push_entry(EntryKind::Error, format!("{e}")),
            }
            return;
        }
        "/help" => {
            let mut help_lines = String::from("Commands:\n");
            for spec in TOP_LEVEL_COMMANDS {
                help_lines.push_str(&format!(
                    "  {:<26} {}\n",
                    spec.display_label, spec.description
                ));
            }
            help_lines.push_str("\nText editing & selection:\n");
            help_lines.push_str("  Shift+Arrows / Shift+Home/End   Select text in input (Alt+Shift+Left/Right by word)\n");
            help_lines.push_str("  Mouse drag (input/transcript)   Select text in input box or transcript\n");
            help_lines.push_str("  Ctrl+A / Cmd+A                  Select all input text\n");
            help_lines.push_str("  Ctrl+C / Alt+C / Cmd+C          Copy active selection (Ctrl+C quits when nothing selected)\n");
            help_lines.push_str("  Ctrl+X / Alt+X / Cmd+X          Cut selected input text\n");
            help_lines.push_str("  Ctrl+V / Alt+V / Cmd+V          Paste from clipboard (replaces selection)\n");
            help_lines.push_str("  Backspace / Delete              Delete selected input text (or single char)\n");
            help_lines.push_str("\nProviders & example models (type `/provider <name> ` to browse):\n");
            help_lines.push_str("  claude-cli   sonnet, opus, haiku\n");
            help_lines.push_str(
                "  agy-cli      gemini-4-hydrogen-low|medium|high|xhigh, gemini-4-carbon, gemini-4-argon, claude-opus-4-6-thinking\n",
            );
            help_lines.push_str(
                "  bridge       gemini-4-neon (localhost HTTP 127.0.0.1:7878 + .codebox/bridge/request.json)\n",
            );
            help_lines.push_str("  gemini-cli   (default), gemini-2.5-pro, gemini-2.5-flash, gemini-4-neon\n");
            help_lines.push_str("  codex-cli    (default), gpt-5.3-codex, gpt-5.2-codex, gpt-5-mini\n");
            help_lines.push_str("  anthropic / gemini / openai   API providers (require API key)");
            app.push_entry(EntryKind::System, help_lines.trim_end());
            return;
        }
        "/clear" => {
            session.lock().await.clear_history();
            app.context_tokens = 0;
            app.entries.clear();
            app.clear_transcript_selection();
            app.push_entry(
                EntryKind::System,
                "Conversation history and transcript cleared (context reset to 0; session token total retained).",
            );
            return;
        }
        "/status" => {
            let s = session.lock().await;
            let prefix = if s.tokens_estimated && (s.total_session_tokens() > 0 || s.context_tokens > 0) {
                "~"
            } else {
                ""
            };
            let ctx_win = s.context_window_tokens();
            let pct = if ctx_win > 0 {
                ((s.context_tokens as f64 / ctx_win as f64) * 100.0).round() as u64
            } else {
                0
            };
            app.push_entry(
                EntryKind::System,
                format!(
                    "dir={} perm={} provider={} model={} prompts={} history_msgs={} tokens={prefix}{} (in={}, out={}) context={prefix}{}/{} ({pct}%) guardrail_interventions={} touched_files={:?}",
                    s.project_dir().display(),
                    s.permission_mode().as_str(),
                    s.config().provider.provider,
                    s.config().provider.model,
                    s.prompts_completed,
                    s.history_len(),
                    s.total_session_tokens(),
                    s.total_prompt_tokens,
                    s.total_completion_tokens,
                    s.context_tokens,
                    ctx_win,
                    s.total_guardrail_interventions,
                    s.touched_files
                ),
            );
            return;
        }
        "/gates" => {
            spawn_gates(app, tx, active_task);
            return;
        }
        _ => {}
    }

    app.push_entry(EntryKind::User, &prompt);
    if app.provider == "bridge"
        || app.provider == "desktop-bridge"
        || app.provider == "http-bridge"
    {
        let (port, req_file, nudge_summary, timeout_secs) = {
            let s = session.lock().await;
            let bs = s.bridge_settings();
            let dir = bs.resolve_bridge_dir(s.project_dir());
            let nudge_desc = match bs.active_nudge_cmd() {
                Some(cmd) => format!("on ({cmd})"),
                None => "off (use /bridge nudge notify or /bridge nudge cmd)".to_string(),
            };
            (bs.port, dir.join("request.json"), nudge_desc, bs.timeout_secs)
        };
        app.push_entry(
            EntryKind::System,
            format!(
                "Bridge waiting (timeout {timeout_secs}s):\n  Port: {port} (/turn/next)\n  File: {}\n  Nudge: {nudge_summary}",
                req_file.display()
            ),
        );
    }
    let model_label = if app.model.is_empty() {
        "default"
    } else {
        app.model.as_str()
    };
    app.busy_label = Some(format!("{} ({model_label})", app.provider));
    app.busy_since = Some(Instant::now());

    let session = Arc::clone(session);
    let tx = tx.clone();
    *active_task = Some(tokio::spawn(async move {
        let mut s = session.lock().await;
        let res = s.send(&prompt).await.map_err(|e| format!("{e:#}"));
        let _ = tx.send(WorkerEvent::TurnComplete(res));
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_slash_shows_top_level_commands_not_hardcoded_presets() {
        let menu = compute_completions("/", Path::new("/tmp"));
        assert_eq!(menu.items.len(), TOP_LEVEL_COMMANDS.len());
        assert!(menu.items.iter().any(|i| i.insert_text == "/provider "));
        assert!(!menu
            .items
            .iter()
            .any(|i| i.insert_text.contains("Gemini 4 Neon")));
    }

    #[test]
    fn provider_stage_lists_providers_then_all_agy_models_including_neon_and_hydrogen() {
        let prov_menu = compute_completions("/provider ", Path::new("/tmp"));
        assert_eq!(prov_menu.items.len(), PROVIDER_SPECS.len());
        assert!(prov_menu.items.iter().any(|i| i.display_label == "agy-cli"));
        assert!(prov_menu
            .items
            .iter()
            .any(|i| i.display_label == "claude-cli"));

        let agy_models = compute_completions("/provider agy-cli ", Path::new("/tmp"));
        assert!(!agy_models
            .items
            .iter()
            .any(|i| i.display_label == "gemini-4-neon"));
        assert!(agy_models
            .items
            .iter()
            .any(|i| i.display_label == "gemini-4-hydrogen-high"));
        assert!(agy_models
            .items
            .iter()
            .any(|i| i.display_label == "gemini-4-hydrogen-low"));
        assert!(agy_models
            .items
            .iter()
            .any(|i| i.display_label == "gemini-4-hydrogen-xhigh"));

        let gemini_api_models = compute_completions("/provider gemini ", Path::new("/tmp"));
        assert!(gemini_api_models
            .items
            .iter()
            .any(|i| i.display_label == "gemini-4-neon"));

        let hydro_filtered = compute_completions("/provider agy-cli hydro", Path::new("/tmp"));
        assert_eq!(hydro_filtered.items.len(), 4);
        assert!(hydro_filtered
            .items
            .iter()
            .all(|i| i.display_label.contains("hydrogen")));
    }

    #[test]
    fn direct_model_shortcut_and_custom_model_passthrough_work() {
        let hydro = compute_completions("/hydrogen", Path::new("/tmp"));
        assert!(hydro
            .items
            .iter()
            .any(|i| i.insert_text == "/provider agy-cli gemini-4-hydrogen-high"));

        let custom = compute_completions("/provider agy-cli my-future-model", Path::new("/tmp"));
        assert!(custom.items.is_empty());
    }

    #[test]
    fn tab_opens_palette_and_drills_through_provider_and_model_stages() {
        let mut app = AppState::new(
            PathBuf::from("/tmp"),
            "claude-cli".into(),
            "sonnet".into(),
        );
        assert!(app.palette_autocomplete());
        assert_eq!(app.input, "/");

        app.input = "/provider ".to_string();
        app.cursor_byte = app.input.len();
        app.sync_palette_selection();
        // Second provider is agy-cli
        assert!(app.palette_next());
        assert!(app.palette_autocomplete());
        assert_eq!(app.input, "/provider agy-cli ");

        let models = app.active_completions();
        assert!(models
            .items
            .iter()
            .any(|i| i.display_label == "gemini-4-hydrogen-high"));
        assert!(models
            .items
            .iter()
            .any(|i| i.display_label == "gemini-4-hydrogen-xhigh"));
    }

    #[test]
    fn bridge_command_and_nudge_completions_are_discoverable() {
        let sub = compute_completions("/bridge ", Path::new("/tmp"));
        assert!(sub.items.iter().any(|i| i.insert_text == "/bridge status"));
        assert!(sub.items.iter().any(|i| i.insert_text == "/bridge nudge "));
    }

    #[test]
    fn layout_input_soft_wraps_words_and_tracks_cursor() {
        let text = "hello world from codebox";
        let layout = layout_input(text, text.len(), 12);
        // "hello world " (12) -> "from codebox" (12) + trailing empty cursor row
        assert_eq!(layout.lines.len(), 3);
        assert_eq!(&text[layout.lines[0].byte_start..layout.lines[0].byte_end], "hello world ");
        assert_eq!(&text[layout.lines[1].byte_start..layout.lines[1].byte_end], "from codebox");
        assert_eq!(layout.cursor_row, 2);
        assert_eq!(layout.cursor_col, 0);

        // Cursor right on 'f' in "from" should be on row 1, col 0
        let mid = layout_input(text, 12, 12);
        assert_eq!(mid.cursor_row, 1);
        assert_eq!(mid.cursor_col, 0);
    }

    #[test]
    fn layout_input_hard_breaks_long_tokens_and_handles_newlines() {
        let text = "abcdefghijkl\nxy";
        let layout = layout_input(text, text.len(), 5);
        assert_eq!(layout.lines.len(), 4);
        assert_eq!(&text[layout.lines[0].byte_start..layout.lines[0].byte_end], "abcde");
        assert_eq!(&text[layout.lines[1].byte_start..layout.lines[1].byte_end], "fghij");
        assert_eq!(&text[layout.lines[2].byte_start..layout.lines[2].byte_end], "kl");
        assert_eq!(&text[layout.lines[3].byte_start..layout.lines[3].byte_end], "xy");
        assert_eq!(layout.cursor_row, 3);
        assert_eq!(layout.cursor_col, 2);
    }

    #[test]
    fn input_box_visible_lines_expands_and_caps_safely() {
        assert_eq!(input_box_visible_lines(1, 30), 1);
        assert_eq!(input_box_visible_lines(4, 30), 4);
        assert_eq!(input_box_visible_lines(20, 30), 12);
        // Small terminal keeps space for header (4) + transcript (5) + input borders (2) + footer (1)
        assert_eq!(input_box_visible_lines(10, 14), 2);
    }

    #[test]
    fn vertical_cursor_movement_navigates_wrapped_rows() {
        let mut app = AppState::new(
            PathBuf::from("/tmp"),
            "bridge".into(),
            "gemini-4-neon".into(),
        );
        app.last_input_width = 10;
        app.insert_str("hello world again");
        // Wrapped into "hello " (0..6), "world " (6..12), "again" (12..17) with cursor at (2, 5)
        assert!(app.move_up());
        let l1 = layout_input(&app.input, app.cursor_byte, 10);
        assert_eq!(l1.cursor_row, 1);
        assert!(app.move_up());
        let l0 = layout_input(&app.input, app.cursor_byte, 10);
        assert_eq!(l0.cursor_row, 0);
        assert!(!app.move_up()); // At top row -> falls back to history
        assert!(app.move_down());
        assert!(app.move_down());
        assert!(!app.move_down()); // At bottom row -> falls back to history
    }

    #[test]
    fn insert_str_normalizes_crlf_and_cr() {
        let mut app = AppState::new(
            PathBuf::from("/tmp"),
            "bridge".into(),
            "gemini-4-neon".into(),
        );
        app.insert_str("line1\r\nline2\rline3");
        assert_eq!(app.input, "line1\nline2\nline3");
        assert_eq!(app.cursor_byte, app.input.len());
    }

    fn render_rows(app: &mut AppState, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
        terminal.draw(|f| draw_ui(f, app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..height)
            .map(|y| (0..width).map(|x| buffer[(x, y)].symbol()).collect())
            .collect()
    }

    fn input_box_rows(rows: &[String]) -> &[String] {
        let top = rows.iter().position(|r| r.contains("Input")).unwrap();
        let bottom = rows.iter().rposition(|r| r.starts_with('└')).unwrap();
        &rows[top + 1..bottom]
    }

    #[test]
    fn draw_ui_grows_the_input_box_for_a_wrapped_prompt() {
        let mut app = AppState::new(PathBuf::from("/tmp"), "claude-cli".into(), "sonnet".into());
        app.insert_str("This is a long prompt that keeps going past the edge of the input box so we can see whether it wraps onto a second row END");
        let rows = render_rows(&mut app, 80, 30);
        let input_rows = input_box_rows(&rows);
        assert_eq!(input_rows.len(), 2);
        assert!(input_rows[0].starts_with("│This is a long prompt"));
        assert!(input_rows[1].contains("second row END"));
    }

    #[test]
    fn draw_ui_caps_the_input_box_and_keeps_the_cursor_row_visible() {
        let mut app = AppState::new(PathBuf::from("/tmp"), "claude-cli".into(), "sonnet".into());
        let long: String = (1..=60).map(|i| format!("word{i:02} lorem ipsum ")).collect();
        app.insert_str(&format!("{long}LAST"));
        let rows = render_rows(&mut app, 80, 30);
        let input_rows = input_box_rows(&rows);
        assert_eq!(input_rows.len(), 12);
        assert!(input_rows[11].starts_with("│LAST"));
        assert!(rows.iter().any(|r| r.contains("Input [16/16]")));
    }

    #[test]
    fn input_selection_copy_cut_delete_and_replace_work() {
        let mut app = AppState::new(PathBuf::from("/tmp"), "claude-cli".into(), "sonnet".into());
        app.insert_str("hello world");

        // Select "world" using Shift+Left x 5
        for _ in 0..5 {
            app.move_left_ext(true);
        }
        assert_eq!(app.selected_input_text(), Some("world"));

        // Replace selection by pasting
        app.insert_str("rust");
        assert_eq!(app.input, "hello rust");
        assert_eq!(app.selected_input_text(), None);

        // Select all and delete with Backspace
        app.select_all_input();
        assert_eq!(app.selected_input_text(), Some("hello rust"));
        app.backspace();
        assert_eq!(app.input, "");
        assert_eq!(app.cursor_byte, 0);

        // Word selection and cut
        app.insert_str("alpha beta gamma");
        app.move_word_left_ext(true);
        assert_eq!(app.selected_input_text(), Some("gamma"));
        let cut = app.cut_input_selection();
        assert_eq!(cut.as_deref(), Some("gamma"));
        assert_eq!(app.input, "alpha beta ");
    }

    #[test]
    fn mouse_drag_selects_in_input_and_transcript() {
        let mut app = AppState::new(PathBuf::from("/tmp"), "claude-cli".into(), "sonnet".into());
        app.insert_str("select this text");
        app.push_entry(EntryKind::User, "hello transcript");
        // Draw once to populate inner rects and wrapped_transcript_plain
        let _ = render_rows(&mut app, 80, 30);

        // Drag across "select" in input box (cols 0..6)
        let in_r = app.last_input_inner;
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: in_r.x,
            row: in_r.y,
            modifiers: KeyModifiers::NONE,
        });
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: in_r.x + 6,
            row: in_r.y,
            modifiers: KeyModifiers::NONE,
        });
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: in_r.x + 6,
            row: in_r.y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.selected_input_text(), Some("select"));

        // Drag across "hello transcript" in transcript pane
        let tr_r = app.last_transcript_inner;
        let line_idx = app
            .wrapped_transcript_plain
            .iter()
            .position(|l| l.contains("hello transcript"))
            .unwrap();
        let screen_y = tr_r.y + (line_idx as u16).saturating_sub(app.scroll_offset);
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: tr_r.x + 2,
            row: screen_y,
            modifiers: KeyModifiers::NONE,
        });
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Drag(MouseButton::Left),
            column: tr_r.x + 18,
            row: screen_y,
            modifiers: KeyModifiers::NONE,
        });
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Up(MouseButton::Left),
            column: tr_r.x + 18,
            row: screen_y,
            modifiers: KeyModifiers::NONE,
        });
        assert_eq!(app.selected_input_text(), None);
        assert_eq!(app.selected_transcript_text().as_deref(), Some("hello transcript"));
    }

    #[test]
    fn token_and_context_counter_formats_and_renders_in_header() {
        assert_eq!(format_compact_tokens(420), "420");
        assert_eq!(format_compact_tokens(1_250), "1.2k");
        assert_eq!(format_compact_tokens(12_000), "12k");
        assert_eq!(format_compact_tokens(200_000), "200k");
        assert_eq!(format_compact_tokens(1_000_000), "1M");

        assert_eq!(context_usage_color(20), Color::LightCyan);
        assert_eq!(context_usage_color(75), Color::Yellow);
        assert_eq!(context_usage_color(95), Color::LightRed);

        // Verify token + context row is visible even on an 80-col terminal with long dir/model
        let mut app = AppState::new(
            PathBuf::from("/Users/dev/SequenceTree"),
            "agy-cli".into(),
            "gemini-4-hydrogen-high".into(),
        );
        app.session_prompt_tokens = 10_000;
        app.session_completion_tokens = 2_400;
        app.context_tokens = 4_200;
        app.context_window = 200_000;
        let narrow_rows = render_rows(&mut app, 80, 30);
        assert!(narrow_rows[2].contains("Tokens: 12.4k"));
        assert!(narrow_rows[2].contains("Context: 4.2k/200k (2%)"));

        // Wide terminal also shows in/out breakdown and visual bar
        let wide_rows = render_rows(&mut app, 130, 30);
        assert!(wide_rows[2].contains("Tokens: 12.4k (in 10k / out 2.4k)"));
        assert!(wide_rows[2].contains("Context: 4.2k/200k (2%)"));
        assert!(wide_rows[2].contains("["));

        // Per-response token & context metadata is highlighted, not DarkGray
        let meta_spans = render_assistant_meta_spans(
            "[perm=workspace_write turns=1 tok=1.2k ctx=150k/200k (75%) guardrails=0 touched=0]",
        );
        let tok_span = meta_spans.iter().find(|s| s.content == "tok=1.2k").unwrap();
        assert_eq!(tok_span.style.fg, Some(Color::LightCyan));
        assert!(tok_span.style.add_modifier.contains(Modifier::BOLD));
        let ctx_span = meta_spans
            .iter()
            .find(|s| s.content == "ctx=150k/200k (75%)")
            .unwrap();
        assert_eq!(ctx_span.style.fg, Some(Color::Yellow));
        assert!(ctx_span.style.add_modifier.contains(Modifier::BOLD));
        assert!(meta_spans.iter().all(|s| s.style.fg != Some(Color::DarkGray)));
    }
}
