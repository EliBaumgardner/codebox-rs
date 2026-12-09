//! Native `ratatui` + `crossterm` interactive TUI client.
//!
//! Connects to the persistent `codebox-rig` daemon over a Unix domain socket so
//! visual/UI changes in `codebox-cli` can be rebuilt and hot-reloaded live without
//! restarting `InteractiveSession`, dropping history, or interrupting active turns.

use crate::daemon::{
    format_compact_tokens, source_fingerprint, ChatEntry, ClientCommand, DaemonClient, DaemonEvent,
    DaemonSnapshot, EntryKind, SessionStatusSnapshot, UiDraftState, DAEMON_FINGERPRINT,
};
use anyhow::Result;
use codebox_rig_adapter::{context_window_for_model, expand_user_path};
use crossterm::{
    event::{
        self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, KeyboardEnhancementFlags,
        MouseButton, MouseEvent, MouseEventKind, PopKeyboardEnhancementFlags,
        PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::{
        disable_raw_mode, enable_raw_mode, supports_keyboard_enhancement, EnterAlternateScreen,
        LeaveAlternateScreen,
    },
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout, Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState},
    Frame, Terminal,
};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const SPINNER: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const SELECTION_STYLE: Style = Style::new().bg(Color::Blue).fg(Color::White);
/// How long `crates/codebox-cli` must go unchanged before the watcher starts a hot-reload build,
/// so a multi-file save starts one build rather than one per file.
const HOT_RELOAD_QUIET: Duration = Duration::from_millis(400);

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TerminalZoom {
    In,
    Out,
    Reset,
}

fn parse_zoom_command(arg: &str) -> Result<Option<(TerminalZoom, u8)>, String> {
    let mut parts = arg.split_whitespace();
    let Some(first) = parts.next() else {
        return Ok(None);
    };
    let action = match first.to_lowercase().as_str() {
        "in" | "+" | "=" | "up" | "bigger" => TerminalZoom::In,
        "out" | "-" | "_" | "down" | "smaller" => TerminalZoom::Out,
        "reset" | "0" | "default" => TerminalZoom::Reset,
        other => {
            return Err(format!(
                "Unknown /zoom option `{other}`. Use: in [N] | out [N] | reset"
            ));
        }
    };
    let steps = match parts.next() {
        Some(raw) => {
            let parsed: u8 = raw.parse().map_err(|_| {
                format!("Invalid zoom step count `{raw}` (expected 1..=10)")
            })?;
            if parsed == 0 {
                return Err("Zoom step count must be between 1 and 10".to_string());
            }
            parsed.clamp(1, 10)
        }
        None => 1,
    };
    if let Some(extra) = parts.next() {
        return Err(format!("Unexpected extra /zoom argument `{extra}`"));
    }
    Ok(Some((action, if action == TerminalZoom::Reset { 1 } else { steps })))
}

fn apply_terminal_zoom(action: TerminalZoom, steps: u8) -> Result<&'static str, String> {
    let steps = steps.clamp(1, 10);

    if std::env::var_os("KITTY_WINDOW_ID").is_some_and(|v| !v.is_empty()) {
        let delta = match action {
            TerminalZoom::In => format!("+{}", u16::from(steps) * 2),
            TerminalZoom::Out => format!("-{}", u16::from(steps) * 2),
            TerminalZoom::Reset => "0".to_string(),
        };
        let out = StdCommand::new("kitten")
            .args(["@", "set-font-size", "--", &delta])
            .output()
            .map_err(|e| format!("kitten unavailable: {e}"))?;
        if out.status.success() {
            return Ok("Kitty");
        }
        return Err(format!(
            "kitten exited with {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }

    #[cfg(target_os = "macos")]
    {
        let term_program = std::env::var("TERM_PROGRAM")
            .unwrap_or_default()
            .to_lowercase();
        let is_ghostty = term_program == "ghostty"
            || std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some_and(|v| !v.is_empty());
        let count = if action == TerminalZoom::Reset { 1 } else { steps };

        let (label, script) = if is_ghostty {
            let item = match action {
                TerminalZoom::In => "Increase Font Size",
                TerminalZoom::Out => "Decrease Font Size",
                TerminalZoom::Reset => "Reset Font Size",
            };
            (
                "Ghostty",
                format!(
                    "tell application \"System Events\" to tell process \"Ghostty\" to repeat {count} times\nclick menu item \"{item}\" of menu \"View\" of menu bar 1\nend repeat"
                ),
            )
        } else if term_program.contains("iterm") {
            let item = match action {
                TerminalZoom::In => "Make Text Bigger",
                TerminalZoom::Out => "Make Text Smaller",
                TerminalZoom::Reset => "Normal Size",
            };
            (
                "iTerm2",
                format!(
                    "tell application \"System Events\" to tell process \"iTerm2\" to repeat {count} times\nclick menu item \"{item}\" of menu \"View\" of menu bar 1\nend repeat"
                ),
            )
        } else if term_program == "apple_terminal" {
            let item = match action {
                TerminalZoom::In => "Bigger",
                TerminalZoom::Out => "Smaller",
                TerminalZoom::Reset => "Default Size",
            };
            (
                "Terminal",
                format!(
                    "tell application \"System Events\" to tell process \"Terminal\" to repeat {count} times\nclick menu item \"{item}\" of menu \"View\" of menu bar 1\nend repeat"
                ),
            )
        } else if term_program == "wezterm" {
            let item = match action {
                TerminalZoom::In => "Increase Font Size",
                TerminalZoom::Out => "Decrease Font Size",
                TerminalZoom::Reset => "Reset Font Size",
            };
            (
                "WezTerm",
                format!(
                    "tell application \"System Events\" to tell process \"wezterm-gui\" to repeat {count} times\nclick menu item \"{item}\" of menu \"View\" of menu bar 1\nend repeat"
                ),
            )
        } else {
            let key = match action {
                TerminalZoom::In => "=",
                TerminalZoom::Out => "-",
                TerminalZoom::Reset => "0",
            };
            (
                "terminal",
                format!(
                    "tell application \"System Events\" to repeat {count} times\nkeystroke \"{key}\" using command down\nend repeat"
                ),
            )
        };

        let out = StdCommand::new("osascript")
            .arg("-e")
            .arg(&script)
            .output()
            .map_err(|e| format!("osascript unavailable: {e}"))?;
        if out.status.success() {
            return Ok(label);
        }
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("{label} zoom failed ({}): {stderr}", out.status));
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = (action, steps);
        Err("Automatic terminal zoom requires Kitty or macOS; use your terminal's zoom shortcuts (Ctrl++ / Ctrl+- / Ctrl+0)".to_string())
    }
}

fn trigger_terminal_zoom(app: &mut AppState, action: TerminalZoom, steps: u8) {
    match apply_terminal_zoom(action, steps) {
        Ok(term) => {
            let msg = match action {
                TerminalZoom::In if steps > 1 => format!("Zoomed in x{steps} ({term})"),
                TerminalZoom::In => format!("Zoomed in ({term})"),
                TerminalZoom::Out if steps > 1 => format!("Zoomed out x{steps} ({term})"),
                TerminalZoom::Out => format!("Zoomed out ({term})"),
                TerminalZoom::Reset => format!("Reset text size ({term})"),
            };
            app.set_clipboard_notice(msg);
        }
        Err(err) => app.set_clipboard_notice(format!("Zoom failed: {err}")),
    }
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
    cache_read_tokens: u64,
    context_tokens: u64,
    context_window: u64,
    estimated: bool,
    inner_width: usize,
) -> Line<'static> {
    let new_prompt_tokens = prompt_tokens.saturating_sub(cache_read_tokens);
    let session_tokens = new_prompt_tokens + completion_tokens;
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
        if cache_read_tokens > 0 {
            spans.push(Span::styled(
                format!(
                    " (in {prefix}{} / out {prefix}{} | cache {})",
                    format_compact_tokens(new_prompt_tokens),
                    format_compact_tokens(completion_tokens),
                    format_compact_tokens(cache_read_tokens),
                ),
                Style::default().fg(Color::Gray),
            ));
        } else {
            spans.push(Span::styled(
                format!(
                    " (in {prefix}{} / out {prefix}{})",
                    format_compact_tokens(new_prompt_tokens),
                    format_compact_tokens(completion_tokens),
                ),
                Style::default().fg(Color::Gray),
            ));
        }
    } else if cache_read_tokens > 0 {
        spans.push(Span::styled(
            format!(" (cache {})", format_compact_tokens(cache_read_tokens)),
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
        insert_text: "/compact",
        display_label: "/compact",
        description: "Compact older history into a structured checkpoint and reset CLI resume",
        runnable: true,
    },
    TopCommandSpec {
        insert_text: "/clear",
        display_label: "/clear",
        description: "Reset conversation history and clear transcript",
        runnable: true,
    },
    TopCommandSpec {
        insert_text: "/reload",
        display_label: "/reload",
        description: "Rebuild & hot-swap only the TUI while keeping the live daemon session",
        runnable: true,
    },
    TopCommandSpec {
        insert_text: "/hotreload ",
        display_label: "/hotreload <on|off|status>",
        description: "Toggle automatic TUI hot-reloading when codebox-cli sources change",
        runnable: false,
    },
    TopCommandSpec {
        insert_text: "/restart",
        display_label: "/restart",
        description: "Hot-swap TUI (or full rebuild if harness changed), keeping this conversation",
        runnable: true,
    },
    TopCommandSpec {
        insert_text: "/zoom ",
        display_label: "/zoom <in|out|reset> [N]",
        description: "Change terminal text size (Alt/Ctrl/Cmd + =/-/0)",
        runnable: false,
    },
    TopCommandSpec {
        insert_text: "/help",
        display_label: "/help",
        description: "Show commands, providers, models, and keybindings",
        runnable: true,
    },
    TopCommandSpec {
        insert_text: "/exit",
        display_label: "/exit",
        description: "Quit codebox-rig TUI and shut down daemon",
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

fn complete_hotreload_command(rest: &str) -> CompletionMenu {
    let q = rest.trim().to_lowercase();
    let opts = [
        ("/hotreload on", "on", "Auto-rebuild & hot-swap TUI when codebox-cli changes", true),
        ("/hotreload off", "off", "Disable automatic TUI hot-reloading (use /reload manually)", true),
        ("/hotreload status", "status", "Show current hot-reload watcher status", true),
    ];
    let items = opts
        .into_iter()
        .filter(|(_, label, desc, _)| {
            q.is_empty()
                || label.starts_with(&q)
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
        title: " TUI Hot-Reload ".to_string(),
        items,
    }
}

fn complete_zoom_command(rest: &str) -> CompletionMenu {
    let q = rest.trim().to_lowercase();
    let opts = [
        ("/zoom in", "in", "Increase terminal text size (+)", true),
        ("/zoom out", "out", "Decrease terminal text size (-)", true),
        ("/zoom reset", "reset", "Reset terminal text size to default (0)", true),
    ];
    let items = opts
        .into_iter()
        .filter(|(_, label, desc, _)| {
            q.is_empty()
                || label.starts_with(&q)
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
        title: " Text Zoom ".to_string(),
        items,
    }
}

fn compute_completions(input: &str, project_dir: &Path) -> CompletionMenu {
    if !input.starts_with('/') || input.contains('\n') {
        return CompletionMenu::default();
    }

    if let Some(rest) = input.strip_prefix("/zoom ") {
        return complete_zoom_command(rest);
    }

    if let Some(rest) = input.strip_prefix("/hotreload ") {
        return complete_hotreload_command(rest);
    }

    if let Some(rest) = input.strip_prefix("/bridge ") {
        return complete_bridge_command(rest);
    }

    if let Some(rest) = input.strip_prefix("/cd ") {
        return complete_directories(rest, project_dir);
    }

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

enum LocalWorkerEvent {
    HotReloadBuilt {
        source_time: SystemTime,
        res: Result<(), String>,
    },
    FullRestartBuilt(Result<(), String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoopState {
    Running,
    Quit,
    HotReload,
    FullRestart,
}

pub enum TuiExit {
    Quit,
    HotReload {
        socket_path: PathBuf,
        draft_path: PathBuf,
    },
    FullRestart(PathBuf),
}

#[derive(Clone, Copy)]
enum BuildProfile {
    Release,
    Debug,
}

#[derive(Clone)]
struct RigBuild {
    workspace: PathBuf,
    exe: PathBuf,
    profile: BuildProfile,
}

impl RigBuild {
    fn locate() -> Option<Self> {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent()?.parent()?.to_path_buf();
        let exe = fs::canonicalize(std::env::current_exe().ok()?).ok()?;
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

    fn tui_source_time(&self) -> Option<SystemTime> {
        newest_build_input_time(&self.workspace.join("crates/codebox-cli"))
    }

    fn built_time(&self) -> Option<SystemTime> {
        fs::metadata(&self.exe).and_then(|m| m.modified()).ok()
    }

    fn is_tui_stale(&self) -> bool {
        let Some(built) = self.built_time() else {
            return false;
        };
        self.tui_source_time().is_some_and(|newest| newest > built)
    }

    /// True when `daemon.rs` on disk differs from the source the running daemon was built from,
    /// so a TUI-only swap would leave the daemon on old code: only a full restart updates it.
    fn is_daemon_stale(&self, daemon_fingerprint: u64) -> bool {
        let daemon_source = self.workspace.join("crates/codebox-cli/src/daemon.rs");
        fs::read_to_string(daemon_source)
            .is_ok_and(|source| source_fingerprint(&source) != daemon_fingerprint)
    }

    fn is_harness_stale(&self) -> bool {
        let Some(built) = self.built_time() else {
            return false;
        };
        let root_toml_newer = fs::metadata(self.workspace.join("Cargo.toml"))
            .and_then(|m| m.modified())
            .ok()
            .is_some_and(|t| t > built);
        if root_toml_newer {
            return true;
        }
        for crate_name in [
            "codebox-guardrails",
            "codebox-cxx",
            "codebox-runtime",
            "codebox-rig-adapter",
        ] {
            if newest_build_input_time(&self.workspace.join("crates").join(crate_name))
                .is_some_and(|newest| newest > built)
            {
                return true;
            }
        }
        false
    }
}

/// The newest time among the files `cargo build` compiles into a crate's binary: its manifest, its
/// build script and everything under `src/`. Files under `tests/`, `benches/` and `examples/` are
/// left out: a build of the binary never compiles them, so the binary's time would not move after
/// one changed and a restart could never clear the staleness it reported.
fn newest_build_input_time(crate_dir: &Path) -> Option<SystemTime> {
    let modified = |path: PathBuf| fs::metadata(path).and_then(|m| m.modified()).ok();
    [
        modified(crate_dir.join("Cargo.toml")),
        modified(crate_dir.join("build.rs")),
        newest_source_time(&crate_dir.join("src")),
    ]
    .into_iter()
    .max()
    .flatten()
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

static KEYBOARD_ENHANCEMENT_ACTIVE: AtomicBool = AtomicBool::new(false);

fn pop_keyboard_enhancement_if_active(stdout: &mut io::Stdout) {
    if KEYBOARD_ENHANCEMENT_ACTIVE.swap(false, Ordering::SeqCst) {
        let _ = execute!(stdout, PopKeyboardEnhancementFlags);
    }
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
        if supports_keyboard_enhancement().unwrap_or(false) {
            let flags = KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES
                | KeyboardEnhancementFlags::REPORT_ALTERNATE_KEYS
                | KeyboardEnhancementFlags::REPORT_ALL_KEYS_AS_ESCAPE_CODES;
            if execute!(stdout, PushKeyboardEnhancementFlags(flags)).is_ok() {
                KEYBOARD_ENHANCEMENT_ACTIVE.store(true, Ordering::SeqCst);
            }
        }
        let backend = CrosstermBackend::new(stdout);
        let terminal = Terminal::new(backend)?;
        Ok(terminal)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        pop_keyboard_enhancement_if_active(&mut stdout);
        let _ = execute!(
            stdout,
            LeaveAlternateScreen,
            DisableMouseCapture,
            DisableBracketedPaste
        );
    }
}

struct AppState {
    session_id: String,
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
    session_cache_read_tokens: u64,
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
    hot_reload_enabled: bool,
    hot_reload_building: bool,
    pending_hot_reload: bool,
    hot_reload_notice: Option<(String, Instant)>,
    loop_state: LoopState,
    restart_state_path: Option<PathBuf>,
    daemon_fingerprint: u64,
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
            session_id: String::new(),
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
            session_cache_read_tokens: 0,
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
            hot_reload_enabled: true,
            hot_reload_building: false,
            pending_hot_reload: false,
            hot_reload_notice: None,
            loop_state: LoopState::Running,
            restart_state_path: None,
            daemon_fingerprint: DAEMON_FINGERPRINT,
        }
    }

    fn from_snapshot(snap: DaemonSnapshot) -> Self {
        let mut app = Self::new(
            snap.status.project_dir.clone(),
            snap.status.provider.clone(),
            snap.status.model.clone(),
        );
        app.session_id = snap.session_id;
        app.daemon_fingerprint = snap.daemon_fingerprint;
        app.entries = snap.entries;
        app.input_history = snap.input_history;
        app.apply_status(snap.status);
        app
    }

    fn apply_status(&mut self, st: SessionStatusSnapshot) {
        if st.project_dir != self.project_dir {
            self.project_dir = st.project_dir;
            self.project_name = self
                .project_dir
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| self.project_dir.display().to_string());
        }
        self.provider = st.provider;
        self.model = st.model;
        self.bridge_nudge_enabled = st.bridge_nudge_enabled;
        self.last_mode = st.last_mode;
        self.permission_mode = st.permission_mode;
        self.prompts_completed = st.prompts_completed;
        self.guardrail_interventions = st.guardrail_interventions;
        self.touched_files = st.touched_files;
        self.session_prompt_tokens = st.session_prompt_tokens;
        self.session_completion_tokens = st.session_completion_tokens;
        self.session_cache_read_tokens = st.session_cache_read_tokens;
        self.context_tokens = st.context_tokens;
        self.context_window = st.context_window;
        self.tokens_estimated = st.tokens_estimated;
        self.busy_label = st.busy_label;
        self.busy_since = st
            .busy_elapsed_ms
            .map(|ms| Instant::now() - Duration::from_millis(ms));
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

    fn set_hot_reload_notice(&mut self, msg: impl Into<String>) {
        self.hot_reload_notice = Some((msg.into(), Instant::now()));
    }

    fn active_hot_reload_notice(&self) -> Option<&str> {
        self.hot_reload_notice.as_ref().and_then(|(msg, at)| {
            if at.elapsed() < Duration::from_millis(4000) {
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
        if self.palette_dismissed {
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
        if self.input.is_empty() {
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
                if mouse.modifiers.contains(KeyModifiers::CONTROL) {
                    trigger_terminal_zoom(self, TerminalZoom::In, 1);
                } else if self.last_input_inner.contains(pos) {
                    self.input_scroll = self.input_scroll.saturating_sub(1);
                } else {
                    self.auto_scroll = false;
                    self.scroll_offset = self.scroll_offset.saturating_sub(3);
                }
            }
            MouseEventKind::ScrollDown => {
                if mouse.modifiers.contains(KeyModifiers::CONTROL) {
                    trigger_terminal_zoom(self, TerminalZoom::Out, 1);
                } else if self.last_input_inner.contains(pos) {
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

    let has_footer_notice =
        app.active_clipboard_notice().is_some() || app.active_hot_reload_notice().is_some();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(4),
            Constraint::Min(5),
            Constraint::Length(input_height),
            Constraint::Length(if has_footer_notice { 1 } else { 0 }),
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

    // 1. Header / status bar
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
            " dir: {} | perm: {} | {} ({}){} | guard: {} | files: {}",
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
        app.session_cache_read_tokens,
        app.context_tokens,
        app.context_window,
        app.tokens_estimated,
        header_inner_width,
    );
    let header_title = if app.hot_reload_building {
        let spin = SPINNER[app.spinner_idx % SPINNER.len()];
        format!(" codebox-rig  {spin} reloading ")
    } else {
        " codebox-rig ".to_string()
    };
    let header = Paragraph::new(vec![header_info_line, token_context_line]).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(if app.hot_reload_building {
                Style::default().fg(Color::Magenta)
            } else {
                Style::default().fg(Color::Blue)
            })
            .title(header_title),
    );
    frame.render_widget(header, chunks[0]);

    // 2. Transcript pane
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
        format!(" Transcript  {spin} {label} ({secs:.1}s) ")
    } else if app.normalized_transcript_selection().is_some() {
        " Transcript (selection) ".to_string()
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

    // 2b. Floating completion palette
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
        let popup_title = format!(" {}{count_hint} ", menu.title.trim());

        frame.render_widget(Clear, popup_rect);
        let popup = Paragraph::new(popup_lines).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Cyan))
                .title(popup_title),
        );
        frame.render_widget(popup, popup_rect);
    }

    // 3. Input box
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
        format!(" Input{line_badge} (busy) ")
    } else if let Some((s, e)) = input_sel {
        let sel_chars = app.input[s..e].chars().count();
        format!(" Input{line_badge} ({sel_chars} selected) ")
    } else {
        format!(" Input{line_badge} ")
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

    let max_x = chunks[2].x + chunks[2].width.saturating_sub(2);
    let max_y = chunks[2].y + chunks[2].height.saturating_sub(2);
    let cursor_x = (chunks[2].x + 1 + input_layout.cursor_col as u16).min(max_x);
    let cursor_y =
        (chunks[2].y + 1 + input_layout.cursor_row.saturating_sub(input_scroll) as u16).min(max_y);
    frame.set_cursor_position(Position::new(cursor_x, cursor_y));

    // 4. Transient notice bar (only shown when a notice is active)
    if let Some(notice) = app.active_clipboard_notice() {
        let footer = Paragraph::new(format!(" {notice}"))
            .style(Style::default().fg(Color::Green).add_modifier(Modifier::BOLD));
        frame.render_widget(footer, chunks[3]);
    } else if let Some(notice) = app.active_hot_reload_notice() {
        let footer = Paragraph::new(format!(" {notice}"))
            .style(Style::default().fg(Color::Magenta).add_modifier(Modifier::BOLD));
        frame.render_widget(footer, chunks[3]);
    }
}

pub async fn run_tui_client(
    socket_path: PathBuf,
    ui_draft_path: Option<PathBuf>,
    hot_reload_opt_in: bool,
) -> Result<TuiExit> {
    let sock_for_panic = socket_path.clone();
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        pop_keyboard_enhancement_if_active(&mut stdout);
        let _ = execute!(
            stdout,
            LeaveAlternateScreen,
            DisableMouseCapture,
            DisableBracketedPaste
        );
        eprintln!(
            "\n[codebox-rig TUI crashed: {info}]\nYour daemon session is still alive! Reattach with:\n  codebox-rig --attach {}",
            sock_for_panic.display()
        );
        prev_hook(info);
    }));

    let (mut client, snapshot) = DaemonClient::connect(&socket_path).await?;
    let mut app = AppState::from_snapshot(snapshot);
    app.hot_reload_enabled = hot_reload_opt_in && RigBuild::locate().is_some();
    let mut draft_source_time = None;

    if let Some(draft_path) = ui_draft_path
        && let Ok(draft) = UiDraftState::load_and_remove(&draft_path)
    {
        app.input = draft.input;
        app.cursor_byte = draft.cursor_byte.min(app.input.len());
        app.scroll_offset = draft.scroll_offset;
        app.auto_scroll = draft.auto_scroll;
        app.hot_reload_enabled = draft.hot_reload_enabled && RigBuild::locate().is_some();
        draft_source_time = draft.built_from_source_time;
        if let Some(notice) = draft.reload_notice {
            app.set_hot_reload_notice(notice);
        }
    }

    if app.daemon_fingerprint != DAEMON_FINGERPRINT {
        app.push_entry(
            EntryKind::Error,
            "The running daemon was built from different daemon code than this TUI. Type /restart to restart it on this build.",
        );
    }

    // The watcher starts from the source this binary was built from, not from the source as it is
    // now: a file saved after the last build must still trigger one.
    let build = RigBuild::locate();
    let started_exe_time = build.as_ref().and_then(RigBuild::built_time);
    let mut last_seen_tui_src = draft_source_time.or(started_exe_time);
    let mut last_watch_poll = Instant::now();

    if let Some(ref b) = build {
        if b.is_tui_stale() && !app.hot_reload_enabled {
            app.push_entry(
                EntryKind::System,
                "TUI source is newer than this binary. Type /reload to hot-swap the TUI.",
            );
        }
        if b.is_harness_stale() {
            app.push_entry(
                EntryKind::Error,
                "Harness crate sources are newer than the running daemon. Type /restart to rebuild both daemon and TUI.",
            );
        }
    }

    let _guard = TerminalGuard;
    let mut terminal = TerminalGuard::enter()?;

    let (local_tx, mut local_rx) = mpsc::unbounded_channel::<LocalWorkerEvent>();
    let mut build_task: Option<JoinHandle<()>> = None;

    while app.loop_state == LoopState::Running {
        // 1. Drain local background build results
        while let Ok(ev) = local_rx.try_recv() {
            build_task = None;
            app.hot_reload_building = false;
            match ev {
                LocalWorkerEvent::HotReloadBuilt { source_time, res } => {
                    last_seen_tui_src = Some(source_time);
                    match res {
                        Ok(()) => settle_hot_reload_build(&mut app, &build, started_exe_time),
                        Err(err) => {
                            app.set_hot_reload_notice("Hot-reload build failed (kept live TUI)");
                            app.push_entry(EntryKind::Error, err);
                        }
                    }
                }
                LocalWorkerEvent::FullRestartBuilt(Ok(())) => {
                    let _ = client.send(&ClientCommand::PrepareFullRestart).await;
                }
                LocalWorkerEvent::FullRestartBuilt(Err(err)) => {
                    app.busy_label = None;
                    app.busy_since = None;
                    app.push_entry(EntryKind::Error, err);
                }
            }
        }

        // 2. Swap in a finished hot-reload build once no turn is running and no drag is under way:
        //    an agent's edits are unfinished until its turn ends.
        if app.pending_hot_reload
            && app.busy_label.is_none()
            && !app.input_mouse_dragging
            && !app.transcript_mouse_dragging
        {
            app.pending_hot_reload = false;
            app.loop_state = LoopState::HotReload;
            break;
        }

        // 3. Poll `crates/codebox-cli` source mtime for automatic live TUI hot-reloading. A build
        //    starts only between turns, once the sources have been quiet for HOT_RELOAD_QUIET.
        if app.hot_reload_enabled
            && app.busy_label.is_none()
            && build_task.is_none()
            && last_watch_poll.elapsed() >= Duration::from_millis(500)
        {
            last_watch_poll = Instant::now();
            if let Some(ref b) = build
                && let Some(cur_mtime) = b.tui_source_time()
                && last_seen_tui_src.is_none_or(|prev| cur_mtime > prev)
                && cur_mtime.elapsed().is_ok_and(|quiet| quiet >= HOT_RELOAD_QUIET)
            {
                app.hot_reload_building = true;
                app.set_hot_reload_notice("TUI source changed — building hot-reload...");
                let b_clone = b.clone();
                let tx = local_tx.clone();
                build_task = Some(tokio::spawn(async move {
                    let res = b_clone.run().await;
                    let _ = tx.send(LocalWorkerEvent::HotReloadBuilt {
                        source_time: cur_mtime,
                        res,
                    });
                }));
            }
        }

        if app.busy_label.is_some() || app.hot_reload_building {
            app.spinner_idx = app.spinner_idx.wrapping_add(1);
        }

        terminal.draw(|f| draw_ui(f, &mut app))?;

        // 4. Non-blocking interleaved poll: daemon socket events + crossterm terminal events
        let sleep = tokio::time::sleep(Duration::from_millis(50));
        tokio::pin!(sleep);

        tokio::select! {
            ev_res = client.recv() => {
                match ev_res {
                    Ok(Some(DaemonEvent::Snapshot(snap))) => {
                        app.entries = snap.entries;
                        app.input_history = snap.input_history;
                        app.apply_status(snap.status);
                    }
                    Ok(Some(DaemonEvent::EntryAdded(entry))) => {
                        app.push_entry(entry.kind, entry.text);
                    }
                    Ok(Some(DaemonEvent::EntriesReplaced(entries))) => {
                        app.entries = entries;
                        app.clear_transcript_selection();
                        app.auto_scroll = true;
                    }
                    Ok(Some(DaemonEvent::StatusUpdated(st))) => {
                        app.apply_status(st);
                    }
                    Ok(Some(DaemonEvent::RestartStateReady { state_path })) => {
                        app.restart_state_path = Some(state_path);
                        app.loop_state = LoopState::FullRestart;
                    }
                    Ok(Some(DaemonEvent::ErrorNotice(msg))) => {
                        app.push_entry(EntryKind::Error, msg);
                    }
                    Ok(Some(DaemonEvent::ShuttingDown)) | Ok(None) => {
                        app.loop_state = LoopState::Quit;
                    }
                    Err(err) => {
                        app.push_entry(EntryKind::Error, format!("Daemon connection lost: {err:#}"));
                        app.loop_state = LoopState::Quit;
                    }
                }
            }
            _ = &mut sleep => {
                while event::poll(Duration::from_millis(0))? {
                    match event::read()? {
                        Event::Key(key) if key.kind == KeyEventKind::Press => {
                            handle_key(key, &mut app, &mut client, &build, &local_tx, &mut build_task).await;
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
        }
    }

    if let Some(handle) = build_task.take() {
        handle.abort();
    }

    match app.loop_state {
        LoopState::HotReload => {
            let draft = UiDraftState {
                input: app.input,
                cursor_byte: app.cursor_byte,
                scroll_offset: app.scroll_offset,
                auto_scroll: app.auto_scroll,
                hot_reload_enabled: app.hot_reload_enabled,
                reload_notice: Some("⚡ Hot-reloaded TUI (daemon session preserved)".to_string()),
                built_from_source_time: last_seen_tui_src,
            };
            let sid = if app.session_id.is_empty() {
                "live".to_string()
            } else {
                app.session_id.clone()
            };
            let draft_path = draft.save(&sid)?;
            Ok(TuiExit::HotReload {
                socket_path,
                draft_path,
            })
        }
        LoopState::FullRestart => {
            let path = app
                .restart_state_path
                .ok_or_else(|| anyhow::anyhow!("missing restart state path from daemon"))?;
            Ok(TuiExit::FullRestart(path))
        }
        LoopState::Running | LoopState::Quit => Ok(TuiExit::Quit),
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

fn input_char_for_key(key: &KeyEvent) -> Option<char> {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let super_mod = key.modifiers.contains(KeyModifiers::SUPER);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);
    match key.code {
        KeyCode::Char(' ') if shift && !ctrl && !alt && !super_mod => Some('\n'),
        KeyCode::Char(c) if !ctrl && !super_mod => Some(c),
        _ => None,
    }
}

async fn handle_key(
    key: KeyEvent,
    app: &mut AppState,
    client: &mut DaemonClient,
    build: &Option<RigBuild>,
    local_tx: &mpsc::UnboundedSender<LocalWorkerEvent>,
    build_task: &mut Option<JoinHandle<()>>,
) {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let super_mod = key.modifiers.contains(KeyModifiers::SUPER);
    let alt = key.modifiers.contains(KeyModifiers::ALT);
    let shift = key.modifiers.contains(KeyModifiers::SHIFT);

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
            KeyCode::Char('=' | '+') => {
                trigger_terminal_zoom(app, TerminalZoom::In, 1);
                return;
            }
            KeyCode::Char('-' | '_') => {
                trigger_terminal_zoom(app, TerminalZoom::Out, 1);
                return;
            }
            KeyCode::Char('0') => {
                trigger_terminal_zoom(app, TerminalZoom::Reset, 1);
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
            KeyCode::Char('=' | '+') => {
                trigger_terminal_zoom(app, TerminalZoom::In, 1);
                return;
            }
            KeyCode::Char('-' | '_') => {
                trigger_terminal_zoom(app, TerminalZoom::Out, 1);
                return;
            }
            KeyCode::Char('0') => {
                trigger_terminal_zoom(app, TerminalZoom::Reset, 1);
                return;
            }
            _ => {}
        }
    }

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
                let _ = client.send(&ClientCommand::Shutdown).await;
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
                let _ = client.send(&ClientCommand::Shutdown).await;
                app.loop_state = LoopState::Quit;
                return;
            }
            KeyCode::Char('g') => {
                if app.busy_label.is_none() {
                    let _ = client.send(&ClientCommand::RunGates).await;
                }
                return;
            }
            KeyCode::Char('l') => {
                let _ = client.send(&ClientCommand::ClearTranscriptOnly).await;
                return;
            }
            KeyCode::Char('=' | '+') => {
                trigger_terminal_zoom(app, TerminalZoom::In, 1);
                return;
            }
            KeyCode::Char('-' | '_') => {
                trigger_terminal_zoom(app, TerminalZoom::Out, 1);
                return;
            }
            KeyCode::Char('0') => {
                trigger_terminal_zoom(app, TerminalZoom::Reset, 1);
                return;
            }
            _ => {}
        }
    }

    match key.code {
        KeyCode::Esc => {
            if app.busy_label.is_some() {
                let _ = client.send(&ClientCommand::CancelTurn).await;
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
            submit_local_or_daemon(prompt, app, client, build, local_tx, build_task).await;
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
        KeyCode::Char(_) => {
            if let Some(c) = input_char_for_key(&key) {
                app.insert_char(c);
            }
        }
        _ => {}
    }
}

/// Decides what a successful hot-reload build leads to. A changed `daemon.rs` needs a full
/// restart, since swapping only the TUI would leave the daemon on its old code. A build that did
/// not relink the binary has nothing to swap in, and swapping it would only rebuild again.
fn settle_hot_reload_build(
    app: &mut AppState,
    build: &Option<RigBuild>,
    started_exe_time: Option<SystemTime>,
) {
    let Some(b) = build else {
        app.pending_hot_reload = true;
        return;
    };
    if b.is_daemon_stale(app.daemon_fingerprint) {
        app.set_hot_reload_notice("daemon.rs changed: type /restart to restart the daemon");
        app.push_entry(
            EntryKind::System,
            "daemon.rs changed, so the daemon must restart to run it. Type /restart when ready (it ends a running turn); the TUI stays on this build until then.",
        );
        return;
    }
    if b.built_time().is_some_and(|built| Some(built) <= started_exe_time) {
        app.set_hot_reload_notice("TUI is already up to date");
        return;
    }
    app.pending_hot_reload = true;
    if app.busy_label.is_some() {
        app.set_hot_reload_notice("TUI rebuilt: it swaps in when the turn ends");
    }
}

fn trigger_tui_reload(
    app: &mut AppState,
    build: &Option<RigBuild>,
    local_tx: &mpsc::UnboundedSender<LocalWorkerEvent>,
    build_task: &mut Option<JoinHandle<()>>,
) {
    let Some(b) = build else {
        app.loop_state = LoopState::HotReload;
        return;
    };
    if !b.is_tui_stale() {
        app.loop_state = LoopState::HotReload;
        return;
    }
    if build_task.is_some() {
        app.set_hot_reload_notice("TUI hot-reload build already in progress...");
        return;
    }
    app.hot_reload_building = true;
    app.set_hot_reload_notice("Building TUI hot-reload...");
    let b_clone = b.clone();
    let tx = local_tx.clone();
    let source_time = b.tui_source_time().unwrap_or_else(SystemTime::now);
    *build_task = Some(tokio::spawn(async move {
        let res = b_clone.run().await;
        let _ = tx.send(LocalWorkerEvent::HotReloadBuilt { source_time, res });
    }));
}

async fn submit_local_or_daemon(
    prompt: String,
    app: &mut AppState,
    client: &mut DaemonClient,
    build: &Option<RigBuild>,
    local_tx: &mpsc::UnboundedSender<LocalWorkerEvent>,
    build_task: &mut Option<JoinHandle<()>>,
) {
    if prompt == "/zoom" || prompt.starts_with("/zoom ") {
        let arg = prompt.strip_prefix("/zoom").unwrap_or("").trim();
        match parse_zoom_command(arg) {
            Ok(Some((action, steps))) => trigger_terminal_zoom(app, action, steps),
            Ok(None) => app.push_entry(
                EntryKind::System,
                "Usage: /zoom <in|out|reset> [steps]  (shortcuts: Alt/Ctrl/Cmd + =/-/0, Ctrl+Scroll)",
            ),
            Err(err) => app.push_entry(EntryKind::Error, err),
        }
        return;
    }

    if prompt == "/hotreload" || prompt.starts_with("/hotreload ") {
        let arg = prompt.strip_prefix("/hotreload").unwrap_or("").trim();
        match arg {
            "" | "status" => {
                let state_str = if app.hot_reload_enabled {
                    "on (auto-watching crates/codebox-cli)"
                } else if build.is_none() {
                    "unavailable (binary is not running from its cargo workspace)"
                } else {
                    "off (use /reload for manual hot-swap)"
                };
                app.push_entry(EntryKind::System, format!("TUI hot-reload: {state_str}"));
            }
            "on" => {
                if build.is_some() {
                    app.hot_reload_enabled = true;
                    app.push_entry(
                        EntryKind::System,
                        "TUI auto hot-reload enabled (watching crates/codebox-cli).",
                    );
                } else {
                    app.push_entry(
                        EntryKind::Error,
                        "Hot-reload watcher requires running from the codebox-rs cargo target directory.",
                    );
                }
            }
            "off" => {
                app.hot_reload_enabled = false;
                app.push_entry(
                    EntryKind::System,
                    "TUI auto hot-reload disabled. Use /reload to swap manually.",
                );
            }
            other => {
                app.push_entry(
                    EntryKind::Error,
                    format!("Unknown /hotreload option `{other}`. Use: on | off | status"),
                );
            }
        }
        return;
    }

    match prompt.as_str() {
        "/exit" | "/quit" => {
            let _ = client.send(&ClientCommand::Shutdown).await;
            app.loop_state = LoopState::Quit;
            return;
        }
        "/reload" => {
            trigger_tui_reload(app, build, local_tx, build_task);
            return;
        }
        "/restart" => {
            let Some(b) = build else {
                app.loop_state = LoopState::HotReload;
                return;
            };
            if !b.is_harness_stale() && !b.is_daemon_stale(app.daemon_fingerprint) {
                trigger_tui_reload(app, build, local_tx, build_task);
                return;
            }
            if build_task.is_some() {
                return;
            }
            app.busy_label = Some("Rebuilding codebox-rig (full restart)".to_string());
            app.busy_since = Some(Instant::now());
            let b_clone = b.clone();
            let tx = local_tx.clone();
            *build_task = Some(tokio::spawn(async move {
                let _ = tx.send(LocalWorkerEvent::FullRestartBuilt(b_clone.run().await));
            }));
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
            help_lines.push_str("  Shift+Space / Shift+Enter       Insert newline in input\n");
            help_lines.push_str("  Shift+Arrows / Shift+Home/End   Select text in input (Alt+Shift+Left/Right by word)\n");
            help_lines.push_str("  Mouse drag (input/transcript)   Select text in input box or transcript\n");
            help_lines.push_str("  Ctrl+A / Cmd+A                  Select all input text\n");
            help_lines.push_str("  Ctrl+C / Alt+C / Cmd+C          Copy active selection (Ctrl+C quits when nothing selected)\n");
            help_lines.push_str("  Ctrl+X / Alt+X / Cmd+X          Cut selected input text\n");
            help_lines.push_str("  Ctrl+V / Alt+V / Cmd+V          Paste from clipboard (replaces selection)\n");
            help_lines.push_str("  Backspace / Delete              Delete selected input text (or single char)\n");
            help_lines.push_str("  Alt/Ctrl/Cmd + = / - / 0        Zoom terminal text size in / out / reset (or Ctrl+Scroll)\n");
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
        _ => {}
    }

    if app.busy_label.is_some()
        && !matches!(
            prompt.as_str(),
            "/status" | "/sessions" | "/compact" | "/clear"
        )
        && !prompt.starts_with("/bridge")
        && !prompt.starts_with("/cd ")
        && !prompt.starts_with("/mode ")
        && !prompt.starts_with("/provider ")
        && !prompt.starts_with("/capsule ")
    {
        return;
    }

    if let Err(err) = client.send(&ClientCommand::SubmitPrompt { prompt }).await {
        app.push_entry(
            EntryKind::Error,
            format!("Failed to send command to daemon: {err:#}"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A scratch workspace laid out like the real one, with the binary stamped one step after the
    /// first-written files so each test can write one file after it.
    struct ScratchWorkspace {
        root: PathBuf,
        built: SystemTime,
    }

    impl ScratchWorkspace {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("codebox-stale-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            let old = SystemTime::now() - Duration::from_secs(1000);
            let built = old + Duration::from_secs(100);
            let scratch = Self { root, built };
            for rel in [
                "crates/codebox-rig-adapter/Cargo.toml",
                "crates/codebox-rig-adapter/src/lib.rs",
                "crates/codebox-cli/Cargo.toml",
                "crates/codebox-cli/src/main.rs",
            ] {
                scratch.write(rel, old);
            }
            scratch.write("target/release/codebox-rig", built);
            scratch
        }

        fn write(&self, rel: &str, modified: SystemTime) {
            let path = self.root.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let file = fs::File::create(&path).unwrap();
            file.set_modified(modified).unwrap();
        }

        fn after_build(&self) -> SystemTime {
            self.built + Duration::from_secs(100)
        }

        fn build(&self) -> RigBuild {
            RigBuild {
                workspace: self.root.clone(),
                exe: self.root.join("target/release/codebox-rig"),
                profile: BuildProfile::Release,
            }
        }
    }

    impl Drop for ScratchWorkspace {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn a_test_file_newer_than_the_binary_is_not_stale() {
        let ws = ScratchWorkspace::new("tests-dir");
        ws.write("crates/codebox-rig-adapter/tests/kernel.rs", ws.after_build());
        ws.write("crates/codebox-cli/tests/cli.rs", ws.after_build());
        let build = ws.build();
        assert!(!build.is_harness_stale(), "cargo build never compiles tests/, so /restart could not clear this");
        assert!(!build.is_tui_stale());
    }

    #[test]
    fn a_source_file_newer_than_the_binary_is_stale() {
        let ws = ScratchWorkspace::new("src-dir");
        ws.write("crates/codebox-rig-adapter/src/kernel_session.rs", ws.after_build());
        assert!(ws.build().is_harness_stale());
        assert!(!ws.build().is_tui_stale());
    }

    #[test]
    fn a_manifest_newer_than_the_binary_is_stale() {
        let ws = ScratchWorkspace::new("manifest");
        ws.write("crates/codebox-cli/Cargo.toml", ws.after_build());
        assert!(ws.build().is_tui_stale());
    }

    #[test]
    fn bare_slash_shows_top_level_commands_not_hardcoded_presets() {
        let menu = compute_completions("/", Path::new("/tmp"));
        assert_eq!(menu.items.len(), TOP_LEVEL_COMMANDS.len());
        assert!(menu.items.iter().any(|i| i.insert_text == "/provider "));
        assert!(menu.items.iter().any(|i| i.insert_text == "/reload"));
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
        assert_eq!(layout.lines.len(), 3);
        assert_eq!(&text[layout.lines[0].byte_start..layout.lines[0].byte_end], "hello world ");
        assert_eq!(&text[layout.lines[1].byte_start..layout.lines[1].byte_end], "from codebox");
        assert_eq!(layout.cursor_row, 2);
        assert_eq!(layout.cursor_col, 0);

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
        assert!(app.move_up());
        let l1 = layout_input(&app.input, app.cursor_byte, 10);
        assert_eq!(l1.cursor_row, 1);
        assert!(app.move_up());
        let l0 = layout_input(&app.input, app.cursor_byte, 10);
        assert_eq!(l0.cursor_row, 0);
        assert!(!app.move_up());
        assert!(app.move_down());
        assert!(app.move_down());
        assert!(!app.move_down());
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

        for _ in 0..5 {
            app.move_left_ext(true);
        }
        assert_eq!(app.selected_input_text(), Some("world"));

        app.insert_str("rust");
        assert_eq!(app.input, "hello rust");
        assert_eq!(app.selected_input_text(), None);

        app.select_all_input();
        assert_eq!(app.selected_input_text(), Some("hello rust"));
        app.backspace();
        assert_eq!(app.input, "");
        assert_eq!(app.cursor_byte, 0);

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
        let _ = render_rows(&mut app, 80, 30);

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

        let wide_rows = render_rows(&mut app, 130, 30);
        assert!(wide_rows[2].contains("Tokens: 12.4k (in 10k / out 2.4k)"));
        assert!(wide_rows[2].contains("Context: 4.2k/200k (2%)"));
        assert!(wide_rows[2].contains("["));

        app.session_prompt_tokens = 394_000;
        app.session_completion_tokens = 6_000;
        app.session_cache_read_tokens = 376_000;
        app.context_tokens = 32_000;
        app.context_window = 1_000_000;
        let cached_wide = render_rows(&mut app, 140, 30);
        assert!(
            cached_wide[2].contains("Tokens: 24k (in 18k / out 6k | cache 376k)"),
            "unexpected header row: {}",
            cached_wide[2]
        );
        assert!(cached_wide[2].contains("Context: 32k/1M (3%)"));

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

    #[test]
    fn parse_zoom_command_handles_directions_steps_and_errors() {
        assert_eq!(parse_zoom_command(""), Ok(None));
        assert_eq!(parse_zoom_command("in"), Ok(Some((TerminalZoom::In, 1))));
        assert_eq!(parse_zoom_command("+ 3"), Ok(Some((TerminalZoom::In, 3))));
        assert_eq!(parse_zoom_command("out 2"), Ok(Some((TerminalZoom::Out, 2))));
        assert_eq!(parse_zoom_command("-"), Ok(Some((TerminalZoom::Out, 1))));
        assert_eq!(parse_zoom_command("reset"), Ok(Some((TerminalZoom::Reset, 1))));
        assert_eq!(parse_zoom_command("0"), Ok(Some((TerminalZoom::Reset, 1))));
        assert_eq!(parse_zoom_command("in 99"), Ok(Some((TerminalZoom::In, 10))));
        assert!(parse_zoom_command("in 0").is_err());
        assert!(parse_zoom_command("in abc").is_err());
        assert!(parse_zoom_command("bogus").is_err());
    }

    #[test]
    fn zoom_slash_completions_list_in_out_and_reset() {
        let top = compute_completions("/", Path::new("/tmp"));
        assert!(top.items.iter().any(|i| i.insert_text == "/zoom "));

        let zoom = compute_completions("/zoom ", Path::new("/tmp"));
        assert_eq!(zoom.items.len(), 3);
        assert!(zoom.items.iter().any(|i| i.insert_text == "/zoom in"));
        assert!(zoom.items.iter().any(|i| i.insert_text == "/zoom out"));
        assert!(zoom.items.iter().any(|i| i.insert_text == "/zoom reset"));
    }

    #[test]
    fn input_chrome_omits_embedded_instructions_and_idle_footer() {
        let mut app = AppState::new(PathBuf::from("/tmp"), "claude-cli".into(), "sonnet".into());
        let rows = render_rows(&mut app, 100, 24);
        let input_border = rows.iter().find(|r| r.contains("Input")).unwrap();
        assert!(!input_border.contains("Enter: send"));
        assert!(!input_border.contains("Ctrl+J"));
        assert!(!input_border.contains("commands"));
        assert!(rows.last().unwrap().starts_with('└'));

        app.set_clipboard_notice("Copied 5 chars");
        let rows_with_notice = render_rows(&mut app, 100, 24);
        assert!(rows_with_notice.last().unwrap().contains("Copied 5 chars"));
    }

    #[test]
    fn shift_space_inserts_newline_and_ctrl_j_does_not() {
        let shift_space = KeyEvent::new(KeyCode::Char(' '), KeyModifiers::SHIFT);
        let plain_space = KeyEvent::new(KeyCode::Char(' '), KeyModifiers::NONE);
        let ctrl_j = KeyEvent::new(KeyCode::Char('j'), KeyModifiers::CONTROL);
        let uppercase_a = KeyEvent::new(KeyCode::Char('A'), KeyModifiers::NONE);
        assert_eq!(input_char_for_key(&shift_space), Some('\n'));
        assert_eq!(input_char_for_key(&plain_space), Some(' '));
        assert_eq!(input_char_for_key(&ctrl_j), None);
        assert_eq!(input_char_for_key(&uppercase_a), Some('A'));
    }
}
