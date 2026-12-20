//! Model-window-aware threshold compaction & observation masking for `codebox-rs`.
//!
//! Design invariants:
//! - Never mutates or prunes history on a per-turn sliding window (which would invalidate
//!   Anthropic/OpenAI KV prefix caches on every turn). Both Stage-1 observation masking and
//!   Stage-2 checkpoint compaction only fire when context crosses `effective_threshold` or
//!   when explicitly requested via `/compact`.
//! - Stage-1 observation masking (Lindenbauer et al., 2025, arXiv:2508.21433) masks verbose
//!   stale non-error `ToolResult` payloads outside the recent atomic tail; if that alone
//!   restores comfortable headroom (`< 85%` of `effective_threshold`), full message dropping
//!   is avoided.
//! - Stage-2 checkpoint compaction runs a dedicated Side Constraint (SC) extractor
//!   (Wang et al., 2026, arXiv:2608.11242) that pins user prohibitions, scope limits, and
//!   guardrails verbatim across repeated compactions rather than letting them decay in a
//!   generic summary.
//! - Partitions history into atomic exchange groups so an `Assistant` `ToolCall` batch and its
//!   matching `User` `ToolResult` message are NEVER split across a compaction boundary.
//! - Per-provider defaults (`CompactionConfig::for_provider`) account for model-harness
//!   interaction differences (Li et al., 2026, arXiv:2610.00917).

use crate::directives::is_harness_context;
use rig_core::completion::message::{
    AssistantContent, Message, Text, ToolResultContent, UserContent,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};

/// Estimates token count (~4 chars/token) for a conversation history when a driver
/// does not return provider-reported token usage (e.g. desktop bridge or heuristic mode).
pub fn estimate_message_tokens(messages: &[Message]) -> u64 {
    let mut chars: usize = 0;
    for msg in messages {
        match msg {
            Message::System { content } => chars += content.len(),
            Message::User { content } => {
                for item in content {
                    match item {
                        UserContent::Text(t) => chars += t.text.len(),
                        UserContent::ToolResult(tr) => {
                            chars += tr.name.as_str().len();
                            for c in &tr.content {
                                if let ToolResultContent::Text(t) = c {
                                    chars += t.text.len();
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            Message::Assistant(assistant) => {
                for item in &assistant.content {
                    match item {
                        AssistantContent::Text(t) => chars += t.text.len(),
                        AssistantContent::ToolCall(tc) => {
                            chars += tc.function.name.as_str().len();
                            chars += serde_json::to_string(&tc.function.arguments)
                                .map(|s| s.len())
                                .unwrap_or(0);
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    (chars as u64).div_ceil(4)
}

/// Default user-facing compaction target (200k tokens).
pub const DEFAULT_COMPACTION_TARGET_TOKENS: u64 = 200_000;

/// Minimum headroom reserved below `context_window` so a turn cannot overflow before compaction.
pub const COMPACTION_SAFETY_RESERVE_TOKENS: u64 = 32_000;

/// Absolute floor to prevent degenerate tiny thresholds in tests or tiny-context models.
pub const MIN_COMPACTION_THRESHOLD_TOKENS: u64 = 16_000;

/// Default number of most-recent atomic exchange groups kept unmasked during Stage-1 masking.
pub const DEFAULT_OBSERVATION_MASK_KEEP_RECENT_GROUPS: usize = 4;

/// Default minimum character length for a stale tool observation to be eligible for masking.
pub const DEFAULT_OBSERVATION_MASK_MIN_CHARS: usize = 1_600;

const PINNED_SC_HEADER: &str = "Side Constraints (Pinned — MUST obey):";

/// Configuration controlling when and how observation masking and threshold compaction trigger.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompactionConfig {
    /// Desired compaction threshold in tokens (default: `200_000`).
    pub target_tokens: u64,
    /// Safety headroom reserved below `context_window` (default: `32_000`).
    pub safety_reserve_tokens: u64,
    /// Maximum fraction of `effective_threshold` devoted to the retained verbatim tail (default: 25%).
    pub retained_tail_percent: u64,
    /// Number of most recent atomic exchange groups kept unmasked in Stage-1 observation masking.
    #[serde(default = "default_mask_keep_recent_groups")]
    pub observation_mask_keep_recent_groups: usize,
    /// Minimum character count before a stale non-error tool observation is masked.
    #[serde(default = "default_mask_min_chars")]
    pub observation_mask_min_chars: usize,
}

fn default_mask_keep_recent_groups() -> usize {
    DEFAULT_OBSERVATION_MASK_KEEP_RECENT_GROUPS
}

fn default_mask_min_chars() -> usize {
    DEFAULT_OBSERVATION_MASK_MIN_CHARS
}

impl Default for CompactionConfig {
    fn default() -> Self {
        let target_tokens = std::env::var("CODEBOX_COMPACTION_THRESHOLD")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .filter(|&v| v >= MIN_COMPACTION_THRESHOLD_TOKENS)
            .unwrap_or(DEFAULT_COMPACTION_TARGET_TOKENS);
        Self {
            target_tokens,
            safety_reserve_tokens: COMPACTION_SAFETY_RESERVE_TOKENS,
            retained_tail_percent: 25,
            observation_mask_keep_recent_groups: DEFAULT_OBSERVATION_MASK_KEEP_RECENT_GROUPS,
            observation_mask_min_chars: DEFAULT_OBSERVATION_MASK_MIN_CHARS,
        }
    }
}

impl CompactionConfig {
    /// Returns provider/model-family calibrated defaults (honoring `CODEBOX_COMPACTION_THRESHOLD`).
    pub fn for_provider(provider: &str, model: &str) -> Self {
        let mut cfg = Self::default();
        let p = provider.trim().to_lowercase();
        let m = model.trim().to_lowercase();

        let is_local_small = m.contains("qwen")
            || m.contains("llama")
            || m.contains("mistral")
            || m.contains("deepseek")
            || p == "ollama"
            || p == "local";

        let is_large_frontier = m.contains("claude")
            || m.contains("gemini")
            || matches!(m.as_str(), "sonnet" | "opus")
            || matches!(
                p.as_str(),
                "claude-cli"
                    | "claude_cli"
                    | "claude-code"
                    | "anthropic"
                    | "gemini"
                    | "gemini-cli"
                    | "agy-cli"
                    | "agy"
            );

        if is_local_small {
            cfg.retained_tail_percent = 20;
            cfg.observation_mask_keep_recent_groups = 3;
            cfg.observation_mask_min_chars = 1_200;
        } else if is_large_frontier {
            cfg.retained_tail_percent = 25;
            cfg.observation_mask_keep_recent_groups = 6;
            cfg.observation_mask_min_chars = 2_000;
        }
        cfg
    }

    /// Computes the safe compaction trigger for a specific model's context window.
    ///
    /// - 200k-window models: `min(200_000, 200_000 - 32_000) = 168_000`
    /// - 272k-window models: `min(200_000, 272_000 - 32_000) = 200_000`
    /// - 1M-window models:   `min(200_000, 1_000_000 - 32_000) = 200_000`
    pub fn effective_threshold(&self, context_window: u64) -> u64 {
        if context_window == 0 {
            return self.target_tokens.max(MIN_COMPACTION_THRESHOLD_TOKENS);
        }
        let safe_ceiling = context_window.saturating_sub(self.safety_reserve_tokens);
        self.target_tokens.min(safe_ceiling).max(
            MIN_COMPACTION_THRESHOLD_TOKENS
                .min(context_window / 2)
                .max(1),
        )
    }

    /// Maximum token budget for the verbatim retained tail after compaction.
    pub fn retained_tail_budget(&self, context_window: u64) -> u64 {
        let eff = self.effective_threshold(context_window);
        let pct = self.retained_tail_percent.clamp(10, 40);
        (eff * pct) / 100
    }
}

/// Telemetry emitted whenever Stage-1 observation masking runs.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ObservationMaskReport {
    pub masked_observations: usize,
    pub bytes_saved: usize,
}

/// Telemetry emitted whenever compaction runs (recorded in `RunTraceEvent.extra`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CompactionReport {
    pub compacted: bool,
    pub reason: String,
    pub pre_tokens: u64,
    pub post_tokens: u64,
    pub effective_threshold: u64,
    pub dropped_messages: usize,
    pub retained_messages: usize,
    #[serde(default)]
    pub masked_observations: usize,
    #[serde(default)]
    pub pinned_side_constraints: usize,
}

fn is_tool_result_message(msg: &Message) -> bool {
    match msg {
        Message::User { content } => {
            !content.is_empty()
                && content
                    .iter()
                    .all(|item| matches!(item, UserContent::ToolResult(_)))
        }
        _ => false,
    }
}

fn has_tool_calls(msg: &Message) -> bool {
    match msg {
        Message::Assistant(a) => a
            .content
            .iter()
            .any(|item| matches!(item, AssistantContent::ToolCall(_))),
        _ => false,
    }
}

/// Partitions `messages` into atomic ranges `[start..end)` that can never be split across
/// a compaction boundary (keeping `Assistant(ToolCall)` paired with its `User(ToolResult)`).
pub fn partition_atomic_groups(messages: &[Message]) -> Vec<std::ops::Range<usize>> {
    let mut groups = Vec::new();
    let mut i = 0usize;
    while i < messages.len() {
        let start = i;
        if has_tool_calls(&messages[i]) {
            i += 1;
            while i < messages.len() && is_tool_result_message(&messages[i]) {
                i += 1;
            }
            groups.push(start..i);
        } else {
            i += 1;
            groups.push(start..i);
        }
    }
    groups
}

fn truncate_inline(s: &str, max_chars: usize) -> String {
    let single = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}...")
    } else {
        prefix
    }
}

fn looks_like_side_constraint(clause: &str) -> bool {
    let lower = clause.to_lowercase();
    let cues = [
        "do not ",
        "don't ",
        "dont ",
        "never ",
        "must not ",
        "mustn't ",
        "cannot ",
        "can't ",
        "without ",
        "avoid ",
        "forbidden",
        "prohibit",
        "read-only",
        "readonly",
        "only modify",
        "only edit",
        "only touch",
        "only change",
        "keep ",
        "preserve ",
        "do not modify",
        "do not touch",
        "do not delete",
        "no changes to",
        "make sure not to",
        "be careful not to",
    ];
    cues.iter().any(|cue| lower.contains(cue))
}

/// Dedicated Side Constraint (SC) extractor (Wang et al., 2026, arXiv:2608.11242).
///
/// Extracts user prohibitions, scope limits, and hard invariants from dropped messages AND
/// carries forward pinned constraints from any prior `[COMPACTION_CHECKPOINT]` so constraints
/// never decay across repeated compactions.
pub fn extract_side_constraints(messages: &[Message]) -> Vec<String> {
    let mut constraints: Vec<String> = Vec::new();
    let mut seen_lower: HashSet<String> = HashSet::new();

    let mut push_unique = |raw: &str| {
        let cleaned = truncate_inline(raw.trim().trim_start_matches('-').trim(), 320);
        if cleaned.len() < 8 {
            return;
        }
        let key = cleaned.to_lowercase();
        if seen_lower.insert(key) && constraints.len() < 16 {
            constraints.push(cleaned);
        }
    };

    for msg in messages {
        match msg {
            Message::System { content } if content.starts_with("[COMPACTION_CHECKPOINT]") => {
                let mut in_sc_block = false;
                for line in content.lines() {
                    let t = line.trim();
                    if t == PINNED_SC_HEADER {
                        in_sc_block = true;
                        continue;
                    }
                    if in_sc_block {
                        if t.is_empty() || !t.starts_with("- ") {
                            in_sc_block = false;
                        } else {
                            push_unique(t);
                        }
                    }
                }
            }
            Message::User { content } => {
                for item in content {
                    if let UserContent::Text(t) = item {
                        let clean = t.text.trim();
                        if clean.is_empty() || is_harness_context(clean) {
                            continue;
                        }
                        for line in clean.lines() {
                            for sentence in line.split(['.', ';', '\n']) {
                                let s = sentence.trim();
                                if !s.is_empty() && looks_like_side_constraint(s) {
                                    push_unique(s);
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    constraints
}

pub(crate) enum ToolTextBudget {
    Shared(u64),
    PerResult(u64),
}

pub(crate) fn fit_tool_text(
    history: &mut rig_core::conversation::Conversation,
    parts: (Option<&str>, Option<&str>),
    budget: ToolTextBudget,
) {
    let limit = match budget {
        ToolTextBudget::PerResult(bytes) => bytes as usize,
        ToolTextBudget::Shared(input) => shared_tool_limit(history, parts, input),
    };

    if limit != usize::MAX {
        history.edit_each(
            rig_core::conversation::Author::plugin("request_budget"),
            |entry| shorten_results(entry.message, limit),
        );
    }
}

fn shared_tool_limit(
    history: &rig_core::conversation::Conversation,
    parts: (Option<&str>, Option<&str>),
    input: u64,
) -> usize {
    let mut lengths = Vec::new();
    let mut fixed = rig_memory::request_tokens(parts, &[] as &[Message], None);
    for message in history.messages() {
        if message.results().next().is_none() {
            let single = std::slice::from_ref(message);
            fixed = fixed.saturating_add(rig_memory::request_tokens((None, None), single, None));
        }
        for result in message.results() {
            for item in &result.content {
                if let ToolResultContent::Text(text) = item {
                    lengths.push(text.text.len());
                }
            }
        }
    }

    let mut room = input.saturating_sub(fixed) as usize;
    lengths.sort_unstable();
    let mut limit = room;
    for (index, length) in lengths.iter().enumerate() {
        limit = room / (lengths.len() - index);
        if *length > limit {
            break;
        }
        room -= length;
    }
    if lengths.last().is_none_or(|length| *length <= limit) {
        return usize::MAX;
    }

    settled_limit(limit)
}

/// `limit` lowered to the nearest step of a ladder whose steps are a factor of the square root of two apart.
///
/// The exact shared limit falls a little with every new tool result, and each fall re-cuts every result already
/// shortened, so the request changes near its start on every call and no provider's prefix cache is reused past
/// that point. On the ladder the limit holds still until it has fallen by about 30%, so a shortened result is
/// sent with the same text call after call and is re-cut only when the limit reaches the next step. The cost
/// is up to that 30% less of a long result than the exact limit allowed.
fn settled_limit(limit: usize) -> usize {
    if limit == 0 {
        return 0;
    }
    let power = 1usize << (usize::BITS - 1 - limit.leading_zeros());
    let between = (power as u128 * 1_414_213_562 / 1_000_000_000) as usize;
    if between <= limit { between } else { power }
}

fn shorten_results(message: &Message, limit: usize) -> Option<Message> {
    const NOTICE: &str = "\n[Tool output shortened. Request a narrower range.]\n";

    let Message::User { content } = message else {
        return None;
    };
    let mut content = content.clone();
    let mut changed = false;
    for part in &mut content {
        let UserContent::ToolResult(result) = part else {
            continue;
        };
        for item in &mut result.content {
            let ToolResultContent::Text(text) = item else {
                continue;
            };
            let source = &text.text;
            if source.len() <= limit.max(NOTICE.len()) {
                continue;
            }
            let side = limit.saturating_sub(NOTICE.len()) / 2;
            let first = source.floor_char_boundary(side);
            let last = source.ceil_char_boundary(source.len() - side);
            let excerpt = format!("{}{NOTICE}{}", &source[..first], &source[last..]);

            *text = Text::from(excerpt);
            changed = true;
        }
    }
    changed.then_some(Message::User { content })
}

/// Stage-1 observation masking (Lindenbauer et al., 2025, arXiv:2508.21433).
///
/// Replaces verbose non-error `UserContent::ToolResult` payloads in older atomic groups
/// (outside the most recent `keep_recent_groups`) with compact placeholders while leaving
/// recent tool outputs and all error outputs intact.
pub fn mask_stale_observations(
    messages: &mut [Message],
    keep_recent_groups: usize,
    min_chars_to_mask: usize,
) -> ObservationMaskReport {
    let groups = partition_atomic_groups(messages);
    if groups.len() <= keep_recent_groups {
        return ObservationMaskReport::default();
    }
    let cutoff_group = groups.len().saturating_sub(keep_recent_groups);
    let cutoff_msg_idx = groups[cutoff_group].start;

    let mut report = ObservationMaskReport::default();
    for msg in messages.iter_mut().take(cutoff_msg_idx) {
        if let Message::User { content } = msg {
            for item in content.iter_mut() {
                if let UserContent::ToolResult(tr) = item {
                    if tr.is_error {
                        continue;
                    }
                    let total_bytes: usize = tr
                        .content
                        .iter()
                        .map(|c| match c {
                            ToolResultContent::Text(t) => t.text.len(),
                            _ => 0,
                        })
                        .sum();
                    if total_bytes < min_chars_to_mask {
                        continue;
                    }
                    let already_masked = tr.content.iter().any(|c| match c {
                        ToolResultContent::Text(t) => t.text.starts_with("[OBSERVATION_MASKED:"),
                        _ => false,
                    });
                    if already_masked {
                        continue;
                    }
                    let stub = format!(
                        "[OBSERVATION_MASKED: tool={}, {} bytes omitted; re-read if needed]",
                        tr.name, total_bytes
                    );
                    let saved = total_bytes.saturating_sub(stub.len());
                    tr.content = vec![ToolResultContent::Text(Text::from(stub))];
                    report.masked_observations += 1;
                    report.bytes_saved += saved;
                }
            }
        }
    }

    report
}

/// Builds a deterministic structured checkpoint summarizing `dropped` messages without an LLM call.
fn build_checkpoint_summary(
    dropped: &[Message],
    touched_files: &[String],
    pre_tokens: u64,
    pinned_constraints: &[String],
) -> String {
    let mut user_goals: Vec<String> = Vec::new();
    let mut files_inspected: BTreeSet<String> = BTreeSet::new();
    let mut recent_errors: Vec<String> = Vec::new();
    let mut assistant_notes: Vec<String> = Vec::new();

    for msg in dropped {
        match msg {
            Message::System { content } => {
                // Carry forward any prior compaction checkpoint's key lines concisely.
                if content.starts_with("[COMPACTION_CHECKPOINT]") {
                    let mut in_sc_block = false;
                    for line in content.lines().skip(1) {
                        let t = line.trim();
                        if t == PINNED_SC_HEADER {
                            in_sc_block = true;
                            continue;
                        }
                        if in_sc_block {
                            if t.is_empty() || !t.starts_with("- ") {
                                in_sc_block = false;
                            } else {
                                continue;
                            }
                        }
                        if !t.is_empty()
                            && !t.starts_with("Note:")
                            && !t.starts_with("Compacted ")
                            && !t.starts_with("[/COMPACTION_CHECKPOINT]")
                            && assistant_notes.len() < 12
                        {
                            assistant_notes.push(truncate_inline(t, 160));
                        }
                    }
                }
            }
            Message::User { content } => {
                for item in content {
                    match item {
                        UserContent::Text(t) => {
                            let clean = t.text.trim();
                            if !clean.is_empty() && !is_harness_context(clean) {
                                user_goals.push(truncate_inline(clean, 180));
                            }
                        }
                        UserContent::ToolResult(tr) if tr.is_error => {
                            let body = tr
                                .content
                                .iter()
                                .filter_map(|c| match c {
                                    ToolResultContent::Text(t) => Some(t.text.as_str()),
                                    _ => None,
                                })
                                .collect::<Vec<_>>()
                                .join(" ");
                            recent_errors.push(format!(
                                "{}: {}",
                                tr.name,
                                truncate_inline(&body, 140)
                            ));
                        }
                        _ => {}
                    }
                }
            }
            Message::Assistant(a) => {
                for item in &a.content {
                    match item {
                        AssistantContent::ToolCall(tc) => {
                            if let Some(p) = tc
                                .function
                                .arguments
                                .get("path")
                                .or_else(|| tc.function.arguments.get("file_path"))
                                .and_then(|v| v.as_str())
                            {
                                let line_hint = tc
                                    .function
                                    .arguments
                                    .get("start_line")
                                    .or_else(|| tc.function.arguments.get("offset"))
                                    .and_then(|v| v.as_u64())
                                    .map(|l| format!(":{l}"))
                                    .unwrap_or_default();
                                files_inspected.insert(format!("{p}{line_hint}"));
                            }
                        }
                        AssistantContent::Text(t) => {
                            let clean = t.text.trim();
                            if !clean.is_empty() {
                                assistant_notes.push(truncate_inline(clean, 180));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    let mut out = String::from("[COMPACTION_CHECKPOINT]\n");
    out.push_str(&format!(
        "Compacted {} earlier messages (~{} tokens) to keep context within model limits.\n",
        dropped.len(),
        pre_tokens
    ));
    out.push_str(
        "Note: Line numbers below are pre-compaction approximate anchors; re-read files with `read_file` before editing.\n",
    );

    if !pinned_constraints.is_empty() {
        out.push_str(&format!("\n{PINNED_SC_HEADER}\n"));
        for sc in pinned_constraints {
            out.push_str(&format!("- {sc}\n"));
        }
    }

    if !user_goals.is_empty() {
        out.push_str("\nUser goals / prompts:\n");
        for g in user_goals.iter().take(6) {
            out.push_str(&format!("- {g}\n"));
        }
    }

    if !touched_files.is_empty() {
        out.push_str("\nFiles modified in session:\n");
        for f in touched_files.iter().take(24) {
            out.push_str(&format!("- {f}\n"));
        }
    }

    if !files_inspected.is_empty() {
        out.push_str("\nFiles inspected (approximate anchors):\n");
        for f in files_inspected.iter().take(24) {
            out.push_str(&format!("- {f}\n"));
        }
    }

    if !recent_errors.is_empty() {
        out.push_str("\nRecent tool errors / guardrail feedback:\n");
        for e in recent_errors.iter().rev().take(5).rev() {
            out.push_str(&format!("- {e}\n"));
        }
    }

    if !assistant_notes.is_empty() {
        out.push_str("\nKey earlier findings:\n");
        for note in assistant_notes.iter().rev().take(6).rev() {
            out.push_str(&format!("- {note}\n"));
        }
    }

    out.push_str("[/COMPACTION_CHECKPOINT]");
    out
}

/// Compacts `messages` in-place when `force` is true or when `observed_context_tokens >= effective_threshold`.
///
/// Two-stage pipeline:
/// 1. When triggered by threshold (not `force`), first runs `mask_stale_observations` to replace
///    verbose older tool outputs while keeping conversation structure intact. If estimated tokens
///    drop below 85% of `effective_threshold`, returns early without dropping messages.
/// 2. Otherwise compacts older atomic groups into `[Message::System(checkpoint), ...retained_atomic_tail]`
///    with a dedicated pinned Side Constraints block extracted from dropped history.
///
/// Guarantees:
/// - Never splits an `Assistant(ToolCall)` from its `User(ToolResult)` pair.
/// - Never produces an orphaned `ToolResult` at the start of the retained tail.
/// - Bounds the retained verbatim tail by token budget (`<= 25%` of `effective_threshold`)
///   so compaction cannot thrash on consecutive turns.
pub fn compact_messages_if_needed(
    messages: &mut Vec<Message>,
    observed_context_tokens: u64,
    context_window: u64,
    touched_files: &[String],
    config: CompactionConfig,
    force: bool,
) -> CompactionReport {
    let effective_threshold = config.effective_threshold(context_window);
    let est_tokens = estimate_message_tokens(messages);
    let pre_tokens = observed_context_tokens.max(est_tokens);

    if !force && pre_tokens < effective_threshold {
        return CompactionReport {
            compacted: false,
            reason: "below_threshold".to_string(),
            pre_tokens,
            post_tokens: pre_tokens,
            effective_threshold,
            dropped_messages: 0,
            retained_messages: messages.len(),
            masked_observations: 0,
            pinned_side_constraints: 0,
        };
    }

    // Stage 1: Try observation masking first on automatic threshold crossings.
    let mut masked_observations = 0usize;
    if !force {
        let mask_rep = mask_stale_observations(
            messages,
            config.observation_mask_keep_recent_groups,
            config.observation_mask_min_chars,
        );
        masked_observations = mask_rep.masked_observations;
        if mask_rep.masked_observations > 0 {
            let saved_tokens = (mask_rep.bytes_saved as u64).div_ceil(4);
            let post_mask_tokens = pre_tokens.saturating_sub(saved_tokens);
            let comfortable_ceiling = (effective_threshold * 85) / 100;
            if post_mask_tokens < comfortable_ceiling {
                return CompactionReport {
                    compacted: true,
                    reason: "observation_masked".to_string(),
                    pre_tokens,
                    post_tokens: post_mask_tokens,
                    effective_threshold,
                    dropped_messages: 0,
                    retained_messages: messages.len(),
                    masked_observations,
                    pinned_side_constraints: 0,
                };
            }
        }
    }

    let groups = partition_atomic_groups(messages);
    if groups.len() <= 1 {
        return CompactionReport {
            compacted: false,
            reason: "too_few_groups".to_string(),
            pre_tokens,
            post_tokens: pre_tokens,
            effective_threshold,
            dropped_messages: 0,
            retained_messages: messages.len(),
            masked_observations,
            pinned_side_constraints: 0,
        };
    }

    let tail_budget = config.retained_tail_budget(context_window);
    let mut kept_groups_start = groups.len();
    let mut tail_tokens = 0u64;

    // Walk backward accumulating whole atomic groups up to `tail_budget`.
    // Always keep at least the single most recent atomic group so active turn state survives,
    // unless there is only 1 group (handled above).
    for idx in (0..groups.len()).rev() {
        let range = &groups[idx];
        let g_tokens = estimate_message_tokens(&messages[range.clone()]);
        let is_newest = idx == groups.len() - 1;
        if !is_newest && tail_tokens + g_tokens > tail_budget {
            break;
        }
        // Never keep ALL groups when compacting — must drop at least the oldest group.
        if idx == 0 {
            break;
        }
        tail_tokens += g_tokens;
        kept_groups_start = idx;
    }

    // Ensure the retained tail does not start with an orphaned ToolResult message.
    while kept_groups_start < groups.len()
        && is_tool_result_message(&messages[groups[kept_groups_start].start])
    {
        kept_groups_start += 1;
    }

    let split_idx = if kept_groups_start < groups.len() {
        groups[kept_groups_start].start
    } else {
        messages.len()
    };

    if split_idx == 0 {
        return CompactionReport {
            compacted: false,
            reason: "nothing_to_drop".to_string(),
            pre_tokens,
            post_tokens: pre_tokens,
            effective_threshold,
            dropped_messages: 0,
            retained_messages: messages.len(),
            masked_observations,
            pinned_side_constraints: 0,
        };
    }

    let dropped = &messages[..split_idx];
    let pinned_constraints = extract_side_constraints(dropped);
    let checkpoint_text =
        build_checkpoint_summary(dropped, touched_files, pre_tokens, &pinned_constraints);
    let retained: Vec<Message> = messages[split_idx..].to_vec();
    let dropped_count = dropped.len();

    let mut next_history = Vec::with_capacity(retained.len() + 1);
    next_history.push(Message::System {
        content: checkpoint_text,
    });
    next_history.extend(retained);

    let post_tokens = estimate_message_tokens(&next_history);
    *messages = next_history;

    CompactionReport {
        compacted: true,
        reason: if force {
            "manual_compact".to_string()
        } else {
            "threshold_reached".to_string()
        },
        pre_tokens,
        post_tokens,
        effective_threshold,
        dropped_messages: dropped_count,
        retained_messages: messages.len(),
        masked_observations,
        pinned_side_constraints: pinned_constraints.len(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rig_core::completion::message::{
        AssistantMessage, CallId, Text, ToolCall, ToolFunction, ToolName, ToolResult,
    };
    use serde_json::json;

    #[test]
    fn a_long_turn_keeps_the_latest_diagnostic_until_exact_history_fitting() {
        let name = ToolName::new("shell").unwrap();
        let diagnostic = format!("compiler failure: {}: missing symbol", "detail ".repeat(80));
        let call = Message::Assistant(AssistantMessage::new(vec![AssistantContent::tool_call(
            "check",
            name.clone(),
            json!({"command":"build"}),
        )]));
        let result = Message::tool_result(CallId::from_wire("check"), name, diagnostic);
        let messages = [Message::user("keep this"), call, result];
        let saved = rig_core::conversation::Conversation::from_messages(messages.clone());
        let prompt = "previous output ".repeat(8192);
        let parts = (Some(prompt.as_str()), None);
        let mut shared = saved.request_view();
        let mut local = saved.request_view();

        fit_tool_text(&mut shared, parts, ToolTextBudget::Shared(4096));
        fit_tool_text(&mut local, parts, ToolTextBudget::PerResult(4096));

        assert_ne!(*shared.messages()[2], messages[2]);
        assert_eq!(*local.messages()[2], messages[2]);
        assert_eq!(*saved.messages()[2], messages[2]);
    }

    #[test]
    fn the_shared_limit_rests_on_steps_so_a_shortened_result_keeps_its_text_between_calls() {
        assert_eq!(settled_limit(0), 0);
        assert_eq!(settled_limit(1), 1);
        assert_eq!(settled_limit(4096), 4096);
        assert_eq!(settled_limit(5792), 5792);
        assert_eq!(settled_limit(5791), 4096);
        assert_eq!(settled_limit(8191), 5792);

        let name = ToolName::new("read").unwrap();
        let mut messages = vec![Message::user("keep this")];
        let mut first_texts = Vec::new();
        for step in 0..16 {
            let id = format!("r{step}");
            messages.push(Message::Assistant(AssistantMessage::new(vec![
                AssistantContent::tool_call(id.clone(), name.clone(), json!({"path": id})),
            ])));
            let body = format!("{step}:{}", "x".repeat(3000));
            messages.push(Message::tool_result(CallId::from_wire(&id), name.clone(), body));
            let saved = rig_core::conversation::Conversation::from_messages(messages.clone());
            let mut view = saved.request_view();
            fit_tool_text(&mut view, (Some("system"), None), ToolTextBudget::Shared(12_000));
            let result = view.messages()[2].results().next().unwrap();
            let ToolResultContent::Text(text) = &result.content[0] else {
                panic!()
            };
            first_texts.push(text.text.clone());
        }
        let shortened = first_texts.iter().filter(|text| text.contains("shortened")).count();
        let changes = first_texts.windows(2).filter(|pair| pair[0] != pair[1]).count();
        // With the exact limit this result is re-cut on all 13 calls that shorten it (measured 2026-12-19);
        // on the ladder only when the limit reaches a step: 3002, 2896, 2048, 1448, 1024, 724.
        assert_eq!(shortened, 13, "the budget must cut the early result");
        assert!(changes <= 5, "the first result was re-cut {changes} times in 15 calls");
    }

    #[test]
    fn request_keeps_tool_pairs_and_small_results_without_changing_saved_history() {
        let name = ToolName::new("read").unwrap();
        let source = format!("start{}end", "漢".repeat(18000));
        let big = Message::tool_result(CallId::from_wire("large"), name.clone(), source.clone());
        let small =
            Message::tool_result(CallId::from_wire("small"), name.clone(), "error: missing");
        let call = Message::Assistant(AssistantMessage::new(vec![
            AssistantContent::tool_call("large", name.clone(), json!({"path":"a"})),
            AssistantContent::tool_call("small", name, json!({"path":"b"})),
        ]));
        let messages = [Message::user("keep this"), call, big, small];
        let saved = rig_core::conversation::Conversation::from_messages(messages.clone());
        let mut view = saved.request_view();

        fit_tool_text(
            &mut view,
            (Some("system"), Some("tools")),
            ToolTextBudget::Shared(4096),
        );

        assert_eq!(*view.messages()[0], messages[0]);
        assert_eq!(*view.messages()[1], messages[1]);
        assert_eq!(*view.messages()[3], messages[3]);
        assert_eq!(*saved.messages()[2], messages[2]);
        let result = view.messages()[2].results().next().unwrap();
        assert_eq!(result.call, CallId::from_wire("large"));
        let ToolResultContent::Text(text) = &result.content[0] else {
            panic!()
        };
        assert!(text.text.len() < 4096 && text.text.contains("shortened"));
        assert!(text.text.starts_with("start") && text.text.ends_with("end"));
    }

    #[test]
    fn effective_threshold_respects_200k_target_and_clamps_for_200k_windows() {
        let cfg = CompactionConfig {
            target_tokens: 200_000,
            safety_reserve_tokens: 32_000,
            retained_tail_percent: 25,
            ..CompactionConfig::default()
        };
        assert_eq!(cfg.effective_threshold(200_000), 168_000);
        assert_eq!(cfg.effective_threshold(272_000), 200_000);
        assert_eq!(cfg.effective_threshold(1_000_000), 200_000);
    }

    #[test]
    fn compaction_never_splits_tool_call_and_tool_result_pairs() {
        let mut msgs = vec![
            Message::user("Inspect Engine.cpp and fix the audio bug."),
            Message::Assistant(AssistantMessage::new(vec![
                AssistantContent::Text(Text::from("Reading Engine.cpp.")),
                AssistantContent::ToolCall(ToolCall {
                    id: CallId::from_wire("c1"),
                    function: ToolFunction::new(
                        ToolName::new("read_file").unwrap(),
                        json!({"path": "Source/Engine.cpp", "start_line": 10}),
                    ),
                    native: None,
                }),
            ])),
            Message::User {
                content: vec![UserContent::ToolResult(ToolResult {
                    call: CallId::from_wire("c1"),
                    name: ToolName::new("read_file").unwrap(),
                    content: vec![ToolResultContent::Text(Text::from("x".repeat(4000)))],
                    is_error: false,
                })],
            },
            Message::Assistant(AssistantMessage::new(vec![
                AssistantContent::Text(Text::from("Editing Engine.cpp.")),
                AssistantContent::ToolCall(ToolCall {
                    id: CallId::from_wire("c2"),
                    function: ToolFunction::new(
                        ToolName::new("edit_file").unwrap(),
                        json!({"path": "Source/Engine.cpp"}),
                    ),
                    native: None,
                }),
            ])),
            Message::User {
                content: vec![UserContent::ToolResult(ToolResult {
                    call: CallId::from_wire("c2"),
                    name: ToolName::new("edit_file").unwrap(),
                    content: vec![ToolResultContent::Text(Text::from("Successfully updated."))],
                    is_error: false,
                })],
            },
        ];

        let cfg = CompactionConfig {
            target_tokens: 20_000,
            safety_reserve_tokens: 2_000,
            retained_tail_percent: 25,
            observation_mask_keep_recent_groups: 4,
            observation_mask_min_chars: 1_600,
        };
        let rep = compact_messages_if_needed(
            &mut msgs,
            25_000,
            200_000,
            &["Source/Engine.cpp".to_string()],
            cfg,
            false,
        );

        assert!(rep.compacted);
        assert!(rep.dropped_messages >= 1);
        match &msgs[0] {
            Message::System { content } => {
                assert!(content.contains("[COMPACTION_CHECKPOINT]"));
                assert!(content.contains("Source/Engine.cpp"));
                assert!(content.contains("pre-compaction approximate anchors"));
            }
            other => panic!("expected System checkpoint, got {other:?}"),
        }
        assert!(!is_tool_result_message(&msgs[1]));
    }

    #[test]
    fn harness_context_items_are_not_taken_for_the_users_constraints() {
        let msgs = vec![Message::User {
            content: vec![
                UserContent::Text(Text::from(
                    "[PROJECT_DIRECTIVES fingerprint=abc]\nNever use ternary operators. Do not add code comments.\n[/PROJECT_DIRECTIVES]",
                )),
                UserContent::Text(Text::from(
                    "[SESSION_STATE cwd=/x permission_mode=read_only backend=cxx]",
                )),
                UserContent::Text(Text::from(
                    "[ROUTE independent_analyst] Never adopt the analyst's verdict without your own evidence.",
                )),
                UserContent::Text(Text::from("Fix Engine.cpp. Do not touch the Tests folder.")),
            ],
        }];

        let constraints = extract_side_constraints(&msgs);
        let summary = build_checkpoint_summary(&msgs, &[], 0, &[]);

        assert_eq!(
            constraints,
            vec!["Do not touch the Tests folder".to_string()]
        );
        assert!(
            !summary.contains("PROJECT_DIRECTIVES") && !summary.contains("[ROUTE"),
            "{summary}"
        );
    }

    #[test]
    fn side_constraints_are_pinned_and_survive_repeated_compactions() {
        let mut msgs = vec![
            Message::user(
                "Refactor Engine.cpp. Do not modify Tests/ or remove -fsanitize=realtime. Never use dynamic allocation on the audio thread.",
            ),
            Message::Assistant(AssistantMessage::new(vec![AssistantContent::Text(
                Text::from("Understood, checking Engine.cpp."),
            )])),
            Message::user("Now check Header.h as well."),
            Message::Assistant(AssistantMessage::new(vec![AssistantContent::Text(
                Text::from("Checked Header.h."),
            )])),
        ];

        let cfg = CompactionConfig {
            target_tokens: 16_000,
            safety_reserve_tokens: 1_000,
            retained_tail_percent: 10,
            ..CompactionConfig::default()
        };
        let rep1 = compact_messages_if_needed(&mut msgs, 20_000, 200_000, &[], cfg, true);
        assert!(rep1.compacted);
        assert!(rep1.pinned_side_constraints >= 2);

        let cp1 = match &msgs[0] {
            Message::System { content } => content.clone(),
            other => panic!("expected System checkpoint, got {other:?}"),
        };
        assert!(cp1.contains(PINNED_SC_HEADER));
        assert!(cp1.contains("Do not modify Tests/"));
        assert!(cp1.contains("Never use dynamic allocation"));

        // Second compaction must carry pinned side constraints forward verbatim.
        msgs.push(Message::user("Continue with step 3."));
        msgs.push(Message::Assistant(AssistantMessage::new(vec![
            AssistantContent::Text(Text::from("Step 3 done.")),
        ])));
        let rep2 = compact_messages_if_needed(&mut msgs, 20_000, 200_000, &[], cfg, true);
        assert!(rep2.compacted);
        let cp2 = match &msgs[0] {
            Message::System { content } => content.clone(),
            other => panic!("expected System checkpoint, got {other:?}"),
        };
        assert!(cp2.contains("Do not modify Tests/"));
        assert!(cp2.contains("Never use dynamic allocation"));
    }

    #[test]
    fn stage1_observation_masking_avoids_full_compaction_when_headroom_restored() {
        let mut msgs = vec![
            Message::user("Inspect large files."),
            Message::Assistant(AssistantMessage::new(vec![AssistantContent::ToolCall(
                ToolCall {
                    id: CallId::from_wire("c1"),
                    function: ToolFunction::new(
                        ToolName::new("read_file").unwrap(),
                        json!({"path": "Big.cpp"}),
                    ),
                    native: None,
                },
            )])),
            Message::User {
                content: vec![UserContent::ToolResult(ToolResult {
                    call: CallId::from_wire("c1"),
                    name: ToolName::new("read_file").unwrap(),
                    content: vec![ToolResultContent::Text(Text::from("a".repeat(24_000)))],
                    is_error: false,
                })],
            },
            Message::Assistant(AssistantMessage::new(vec![AssistantContent::ToolCall(
                ToolCall {
                    id: CallId::from_wire("c2"),
                    function: ToolFunction::new(
                        ToolName::new("read_file").unwrap(),
                        json!({"path": "Recent.cpp"}),
                    ),
                    native: None,
                },
            )])),
            Message::User {
                content: vec![UserContent::ToolResult(ToolResult {
                    call: CallId::from_wire("c2"),
                    name: ToolName::new("read_file").unwrap(),
                    content: vec![ToolResultContent::Text(Text::from("b".repeat(4_000)))],
                    is_error: false,
                })],
            },
        ];

        let cfg = CompactionConfig {
            target_tokens: 16_000,
            safety_reserve_tokens: 2_000,
            retained_tail_percent: 25,
            observation_mask_keep_recent_groups: 1,
            observation_mask_min_chars: 1_000,
        };
        let rep = compact_messages_if_needed(&mut msgs, 17_000, 200_000, &[], cfg, false);
        assert!(rep.compacted);
        assert_eq!(rep.reason, "observation_masked");
        assert_eq!(rep.dropped_messages, 0);
        assert_eq!(rep.masked_observations, 1);
        assert_eq!(msgs.len(), 5);
    }

    #[test]
    fn provider_profile_calibrates_local_vs_frontier_defaults() {
        let local = CompactionConfig::for_provider("local", "qwen3-4b-local");
        let claude = CompactionConfig::for_provider("claude-cli", "sonnet");
        assert!(
            local.observation_mask_keep_recent_groups < claude.observation_mask_keep_recent_groups
        );
        assert!(local.observation_mask_min_chars < claude.observation_mask_min_chars);
    }

    #[test]
    fn below_threshold_is_noop_to_preserve_prompt_cache() {
        let mut msgs = vec![
            Message::user("hello"),
            Message::Assistant(AssistantMessage::new(vec![AssistantContent::Text(
                Text::from("hi"),
            )])),
        ];
        let rep = compact_messages_if_needed(
            &mut msgs,
            5_000,
            200_000,
            &[],
            CompactionConfig::default(),
            false,
        );
        assert!(!rep.compacted);
        assert_eq!(msgs.len(), 2);
    }
}
