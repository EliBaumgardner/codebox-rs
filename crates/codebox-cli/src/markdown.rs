//! Markdown-to-`ratatui` renderer with syntax highlighting, tables, and word-aware wrapping.

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};
use regex::Regex;
use std::sync::OnceLock;
use syntect::{
    easy::HighlightLines, highlighting::ThemeSet, parsing::SyntaxSet, util::LinesWithEndings,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Comfortable prose measure (columns) so wide terminals don't stretch text edge-to-edge.
pub const PROSE_MAX_WIDTH: usize = 100;

const CODE_INLINE_BG: Color = Color::Rgb(42, 46, 56);
const CODE_BLOCK_BG: Color = Color::Rgb(30, 34, 42);

/// A styled logical line together with wrapping metadata.
#[derive(Debug, Clone)]
pub struct StyledLine {
    pub line: Line<'static>,
    /// Prefix prepended to continuation lines when this line wraps.
    pub continuation_prefix: Vec<Span<'static>>,
    /// Optional max column cap (prose uses `Some(PROSE_MAX_WIDTH)`, code/tables use `None`).
    pub max_width: Option<usize>,
    /// Whether to wrap at word boundaries (`true` for prose, `false` for preformatted lines).
    pub word_wrap: bool,
}

impl StyledLine {
    pub fn plain(line: Line<'static>) -> Self {
        Self {
            line,
            continuation_prefix: vec![Span::raw("  ")],
            max_width: Some(PROSE_MAX_WIDTH),
            word_wrap: true,
        }
    }

    pub fn raw_full_width(line: Line<'static>) -> Self {
        Self {
            line,
            continuation_prefix: Vec::new(),
            max_width: None,
            word_wrap: false,
        }
    }

    pub fn blank() -> Self {
        Self {
            line: Line::from(""),
            continuation_prefix: Vec::new(),
            max_width: None,
            word_wrap: false,
        }
    }
}

struct HighlightAssets {
    syntax_set: SyntaxSet,
    theme_set: ThemeSet,
}

fn highlight_assets() -> &'static HighlightAssets {
    static ASSETS: OnceLock<HighlightAssets> = OnceLock::new();
    ASSETS.get_or_init(|| HighlightAssets {
        syntax_set: SyntaxSet::load_defaults_newlines(),
        theme_set: ThemeSet::load_defaults(),
    })
}

fn base_indent() -> Span<'static> {
    Span::raw("  ")
}

fn quote_gutter(depth: usize) -> Vec<Span<'static>> {
    let mut spans = vec![base_indent()];
    for _ in 0..depth {
        spans.push(Span::styled(
            "│ ",
            Style::default().fg(crate::theme::active().divider),
        ));
    }
    spans
}

fn heading_style(level: HeadingLevel) -> Style {
    let heading = crate::theme::active().heading;
    match level {
        HeadingLevel::H1 => Style::default()
            .fg(heading[0])
            .add_modifier(Modifier::BOLD | Modifier::UNDERLINED),
        HeadingLevel::H2 => Style::default().fg(heading[1]).add_modifier(Modifier::BOLD),
        HeadingLevel::H3 => Style::default().fg(heading[2]).add_modifier(Modifier::BOLD),
        _ => Style::default().fg(heading[3]).add_modifier(Modifier::BOLD),
    }
}

#[derive(Debug, Clone)]
enum ListKind {
    Unordered,
    Ordered(u64),
}

struct TableState {
    alignments: Vec<Alignment>,
    in_head: bool,
    header_rows: Vec<Vec<Vec<Span<'static>>>>,
    body_rows: Vec<Vec<Vec<Span<'static>>>>,
    current_row: Vec<Vec<Span<'static>>>,
    current_cell: Vec<Span<'static>>,
}

impl TableState {
    fn new(alignments: Vec<Alignment>) -> Self {
        Self {
            alignments,
            in_head: false,
            header_rows: Vec::new(),
            body_rows: Vec::new(),
            current_row: Vec::new(),
            current_cell: Vec::new(),
        }
    }

    fn render(self) -> Vec<StyledLine> {
        let num_cols = self
            .header_rows
            .iter()
            .chain(self.body_rows.iter())
            .map(|r| r.len())
            .max()
            .unwrap_or(0)
            .max(self.alignments.len());
        if num_cols == 0 {
            return Vec::new();
        }

        let mut col_widths = vec![1usize; num_cols];
        for row in self.header_rows.iter().chain(self.body_rows.iter()) {
            for (i, cell) in row.iter().enumerate() {
                let w = spans_display_width(cell);
                if w > col_widths[i] {
                    col_widths[i] = w;
                }
            }
        }

        let border_style = Style::default().fg(crate::theme::active().divider);
        let make_border = |left: &str, mid: &str, right: &str| -> StyledLine {
            let mut s = String::from("  ");
            s.push_str(left);
            for (i, &w) in col_widths.iter().enumerate() {
                if i > 0 {
                    s.push_str(mid);
                }
                s.push_str(&"─".repeat(w + 2));
            }
            s.push_str(right);
            StyledLine::raw_full_width(Line::from(Span::styled(s, border_style)))
        };

        let render_row = |row: &[Vec<Span<'static>>], is_header: bool| -> StyledLine {
            let mut spans = vec![base_indent(), Span::styled("│", border_style)];
            for (i, &w) in col_widths.iter().enumerate() {
                let cell = row.get(i).map(|c| c.as_slice()).unwrap_or(&[]);
                let cell_w = spans_display_width(cell);
                let pad = w.saturating_sub(cell_w);
                let align = self.alignments.get(i).copied().unwrap_or(Alignment::None);
                let (left_pad, right_pad) = match align {
                    Alignment::Right => (pad, 0),
                    Alignment::Center => (pad / 2, pad - pad / 2),
                    _ => (0, pad),
                };
                spans.push(Span::raw(" "));
                if left_pad > 0 {
                    spans.push(Span::raw(" ".repeat(left_pad)));
                }
                for sp in cell {
                    let mut st = sp.style;
                    if is_header {
                        st = st
                            .fg(crate::theme::active().accent)
                            .add_modifier(Modifier::BOLD);
                    }
                    spans.push(Span::styled(sp.content.clone(), st));
                }
                if right_pad > 0 {
                    spans.push(Span::raw(" ".repeat(right_pad)));
                }
                spans.push(Span::raw(" "));
                spans.push(Span::styled("│", border_style));
            }
            StyledLine::raw_full_width(Line::from(spans))
        };

        let mut out = Vec::new();
        out.push(make_border("┌", "┬", "┐"));
        for row in &self.header_rows {
            out.push(render_row(row, true));
        }
        if !self.header_rows.is_empty() && !self.body_rows.is_empty() {
            out.push(make_border("├", "┼", "┤"));
        }
        for row in &self.body_rows {
            out.push(render_row(row, false));
        }
        out.push(make_border("└", "┴", "┘"));
        out
    }
}

fn spans_display_width(spans: &[Span<'_>]) -> usize {
    spans
        .iter()
        .map(|s| UnicodeWidthStr::width(s.content.as_ref()))
        .sum()
}

fn render_code_block(lang: &str, code: &str, quote_depth: usize) -> Vec<StyledLine> {
    let mut out = Vec::new();
    let border_style = Style::default().fg(crate::theme::active().divider);
    let lang_trimmed = lang.trim();

    let mut top_spans = quote_gutter(quote_depth);
    if lang_trimmed.is_empty() {
        top_spans.push(Span::styled(
            "╭────────────────────────────────────────",
            border_style,
        ));
    } else {
        top_spans.push(Span::styled("╭─ ", border_style));
        top_spans.push(Span::styled(
            lang_trimmed.to_string(),
            Style::default()
                .fg(crate::theme::active().accent)
                .add_modifier(Modifier::BOLD),
        ));
        top_spans.push(Span::styled(
            " ──────────────────────────────",
            border_style,
        ));
    }
    out.push(StyledLine::raw_full_width(Line::from(top_spans)));

    let mut gutter = quote_gutter(quote_depth);
    gutter.push(Span::styled("│ ", border_style));

    let assets = highlight_assets();
    let syntax = (!lang_trimmed.is_empty())
        .then(|| {
            assets
                .syntax_set
                .find_syntax_by_token(lang_trimmed)
                .or_else(|| assets.syntax_set.find_syntax_by_name(lang_trimmed))
        })
        .flatten();
    let theme = assets
        .theme_set
        .themes
        .get(crate::theme::active().syntax_theme)
        .or_else(|| assets.theme_set.themes.values().next());

    if let (Some(syntax), Some(theme)) = (syntax, theme) {
        let mut highlighter = HighlightLines::new(syntax, theme);
        for raw_line in LinesWithEndings::from(code) {
            let trimmed_nl = raw_line.trim_end_matches(['\r', '\n']);
            let mut spans = gutter.clone();
            match highlighter.highlight_line(raw_line, &assets.syntax_set) {
                Ok(ranges) => {
                    for (st, piece) in ranges {
                        let text = piece.trim_end_matches(['\r', '\n']);
                        if text.is_empty() {
                            continue;
                        }
                        let fg = Color::Rgb(st.foreground.r, st.foreground.g, st.foreground.b);
                        spans.push(Span::styled(
                            text.to_string(),
                            Style::default().fg(fg).bg(CODE_BLOCK_BG),
                        ));
                    }
                }
                Err(_) => {
                    spans.push(Span::styled(
                        trimmed_nl.to_string(),
                        Style::default()
                            .fg(crate::theme::active().text_muted)
                            .bg(CODE_BLOCK_BG),
                    ));
                }
            }
            out.push(StyledLine {
                line: Line::from(spans),
                continuation_prefix: gutter.clone(),
                max_width: None,
                word_wrap: false,
            });
        }
    } else {
        let fallback_style = Style::default()
            .fg(crate::theme::active().code_inline)
            .bg(CODE_BLOCK_BG);
        for raw_line in code.lines() {
            let mut spans = gutter.clone();
            spans.push(Span::styled(raw_line.to_string(), fallback_style));
            out.push(StyledLine {
                line: Line::from(spans),
                continuation_prefix: gutter.clone(),
                max_width: None,
                word_wrap: false,
            });
        }
    }

    let mut bot_spans = quote_gutter(quote_depth);
    bot_spans.push(Span::styled(
        "╰────────────────────────────────────────",
        border_style,
    ));
    out.push(StyledLine::raw_full_width(Line::from(bot_spans)));
    out
}

const CITATION_EXTENSIONS: &str = "rs|cpp|cc|cxx|c|h|hpp|hh|mm|m|py|ts|tsx|js|jsx|mjs|json|toml|lock|ya?ml|md|txt|html|css|sh|cmake|go|java|kt|swift|rb|lua|sql|proto";

fn to_subscript(n: usize) -> String {
    n.to_string()
        .chars()
        .map(|d| match d {
            '0' => '₀',
            '1' => '₁',
            '2' => '₂',
            '3' => '₃',
            '4' => '₄',
            '5' => '₅',
            '6' => '₆',
            '7' => '₇',
            '8' => '₈',
            '9' => '₉',
            other => other,
        })
        .collect()
}

fn is_subscript_digit(ch: char) -> bool {
    matches!(ch, '₀'..='₉')
}

fn push_styled_text(
    spans: &mut Vec<Span<'static>>,
    text: &str,
    base: Style,
    style_subscripts: bool,
) {
    if !style_subscripts || !text.chars().any(is_subscript_digit) {
        spans.push(Span::styled(text.to_string(), base));
        return;
    }
    let sub_style = Style::default().fg(crate::theme::active().subscript);
    let mut buf = String::new();
    let mut in_sub = false;
    for ch in text.chars() {
        let is_sub = is_subscript_digit(ch);
        if !buf.is_empty() && is_sub != in_sub {
            let st = if in_sub { sub_style } else { base };
            spans.push(Span::styled(std::mem::take(&mut buf), st));
        }
        in_sub = is_sub;
        buf.push(ch);
    }
    if !buf.is_empty() {
        let st = if in_sub { sub_style } else { base };
        spans.push(Span::styled(buf, st));
    }
}

fn paren_citation_group_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        let file_cite = format!(
            r#"`?(?:~|/)?(?:[A-Za-z0-9_.@+-]+/)*[A-Za-z0-9_@+-][A-Za-z0-9_.@+-]*\.(?:{CITATION_EXTENSIONS}):\d+(?:[-–]\d+)?`?"#
        );
        let follow_cite = format!(r#"(?:{file_cite}|`?\d+(?:[-–]\d+)?`?)"#);
        Regex::new(&format!(
            r#"\(\s*(?:(?:see|at)\s+)?({file_cite}(?:\s*[,;]\s*{follow_cite})*)\s*\)"#
        ))
        .unwrap()
    })
}

fn single_citation_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(&format!(
            r#"(`?)((?:~|/)?(?:[A-Za-z0-9_.@+-]+/)*[A-Za-z0-9_@+-][A-Za-z0-9_.@+-]*\.(?:{CITATION_EXTENSIONS})):(\d+(?:[-–]\d+)?)(`?)"#
        ))
        .unwrap()
    })
}

fn references_heading_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"^\s*(?:#{1,6}\s+|\*\*)?(?:References|Citations|Sources)\*?\*?\s*:?\s*$"#)
            .unwrap()
    })
}

fn is_fence_toggle(line: &str) -> Option<char> {
    let trimmed = line.trim_start();
    if trimmed.starts_with("```") {
        Some('`')
    } else if trimmed.starts_with("~~~") {
        Some('~')
    } else {
        None
    }
}

fn intern_citation(refs: &mut Vec<String>, cite: String) -> usize {
    if let Some(pos) = refs.iter().position(|existing| existing == &cite) {
        pos + 1
    } else {
        refs.push(cite);
        refs.len()
    }
}

/// Convert inline `path:line` citations in prose into Unicode subscript markers (`₁`, `₂`, …)
/// and append a dedicated `### References` section at the end. Fenced code blocks and any
/// pre-existing `References`/`Citations` section are left untouched.
fn extract_inline_citations(md: &str) -> String {
    let paren_re = paren_citation_group_re();
    let cite_re = single_citation_re();
    let refs_heading = references_heading_re();

    let mut refs: Vec<String> = Vec::new();
    let mut out_lines: Vec<String> = Vec::new();
    let mut fence_char: Option<char> = None;
    let mut in_refs_section = false;

    for raw_line in md.lines() {
        if in_refs_section {
            out_lines.push(raw_line.to_string());
            continue;
        }
        if let Some(ch) = is_fence_toggle(raw_line) {
            match fence_char {
                Some(open) if open == ch => fence_char = None,
                None => fence_char = Some(ch),
                _ => {}
            }
            out_lines.push(raw_line.to_string());
            continue;
        }
        if fence_char.is_some() {
            out_lines.push(raw_line.to_string());
            continue;
        }
        if refs_heading.is_match(raw_line) {
            in_refs_section = true;
            out_lines.push(raw_line.to_string());
            continue;
        }

        // Pass 1: Pure parenthetical citation groups like `(`foo.rs:10-20`)` -> `₁`.
        let mut pass1 = String::with_capacity(raw_line.len());
        let mut last = 0usize;
        for caps in paren_re.captures_iter(raw_line) {
            let m = caps.get(0).unwrap();
            pass1.push_str(&raw_line[last..m.start()]);
            let inner = &caps[1];
            let mut nums: Vec<usize> = Vec::new();
            let mut last_path: Option<String> = None;
            for part in inner.split([',', ';']) {
                let token = part.trim().trim_matches('`');
                if let Some(c) = cite_re.captures(token) {
                    let path = c[2].to_string();
                    let span = &c[3];
                    let full = format!("{path}:{span}");
                    last_path = Some(path);
                    let idx = intern_citation(&mut refs, full);
                    if !nums.contains(&idx) {
                        nums.push(idx);
                    }
                } else if let Some(prev_path) = &last_path {
                    let clean = token.trim();
                    if !clean.is_empty() {
                        let full = format!("{prev_path}:{clean}");
                        let idx = intern_citation(&mut refs, full);
                        if !nums.contains(&idx) {
                            nums.push(idx);
                        }
                    }
                }
            }
            if nums.is_empty() {
                pass1.push_str(m.as_str());
            } else {
                // Trim a single space before `(` when attached to a preceding non-whitespace token.
                if pass1.ends_with(' ') && !pass1.trim_end().is_empty() {
                    pass1.pop();
                }
                let joined = nums
                    .iter()
                    .map(|&n| to_subscript(n))
                    .collect::<Vec<_>>()
                    .join(",");
                pass1.push_str(&joined);
            }
            last = m.end();
        }
        pass1.push_str(&raw_line[last..]);

        // Pass 2: Remaining inline `path:line` citations keep the path and turn `:line` into a subscript.
        let mut pass2 = String::with_capacity(pass1.len());
        let mut last2 = 0usize;
        for caps in cite_re.captures_iter(&pass1) {
            let m = caps.get(0).unwrap();
            let before = &pass1[..m.start()];
            // Skip URLs or tokens embedded mid-identifier.
            let bad_prefix = before.ends_with("://")
                || before
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '/' || c == ':');
            if bad_prefix {
                continue;
            }
            pass2.push_str(&pass1[last2..m.start()]);
            let open_tick = &caps[1];
            let path = &caps[2];
            let span = &caps[3];
            let close_tick = &caps[4];
            let idx = intern_citation(&mut refs, format!("{path}:{span}"));
            if !open_tick.is_empty() && !close_tick.is_empty() {
                pass2.push('`');
                pass2.push_str(path);
                pass2.push('`');
            } else {
                pass2.push_str(open_tick);
                pass2.push_str(path);
                pass2.push_str(close_tick);
            }
            pass2.push_str(&to_subscript(idx));
            last2 = m.end();
        }
        pass2.push_str(&pass1[last2..]);

        out_lines.push(pass2);
    }

    let mut result = out_lines.join("\n");
    if !refs.is_empty() && !in_refs_section {
        result.push_str("\n\n### References\n");
        for (i, cite) in refs.iter().enumerate() {
            let sub = to_subscript(i + 1);
            result.push_str(&format!("{sub} `{cite}`  \n"));
        }
    }
    result
}

/// Render Markdown text into styled logical lines with wrapping/hanging-indent metadata.
pub fn render_markdown(md: &str) -> Vec<StyledLine> {
    let normalized = extract_inline_citations(md);
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    let parser = Parser::new_ext(&normalized, opts);

    let mut out: Vec<StyledLine> = Vec::new();
    let mut cur_spans: Vec<Span<'static>> = Vec::new();
    let mut cur_cont_prefix: Vec<Span<'static>> = vec![base_indent()];
    let mut style_stack: Vec<Style> = vec![Style::default()];
    let mut list_stack: Vec<ListKind> = Vec::new();
    let mut quote_depth: usize = 0;
    let mut in_code_block = false;
    let mut code_lang = String::new();
    let mut code_buf = String::new();
    let mut link_dest_stack: Vec<String> = Vec::new();
    let mut table: Option<TableState> = None;
    let mut item_needs_marker = false;
    let mut item_cont_indent: usize = 0;
    let mut in_heading = false;

    let ensure_blank_before = |out: &mut Vec<StyledLine>| {
        if let Some(last) = out.last()
            && !last.line.spans.is_empty()
            && last.line.spans.iter().any(|s| !s.content.is_empty())
        {
            out.push(StyledLine::blank());
        }
    };

    let flush_line = |out: &mut Vec<StyledLine>,
                      cur_spans: &mut Vec<Span<'static>>,
                      cur_cont_prefix: &Vec<Span<'static>>| {
        if !cur_spans.is_empty() {
            out.push(StyledLine {
                line: Line::from(std::mem::take(cur_spans)),
                continuation_prefix: cur_cont_prefix.clone(),
                max_width: Some(PROSE_MAX_WIDTH),
                word_wrap: true,
            });
        }
    };

    let start_line_prefix = |cur_spans: &mut Vec<Span<'static>>,
                             cur_cont_prefix: &mut Vec<Span<'static>>,
                             quote_depth: usize,
                             list_stack: &mut [ListKind],
                             item_needs_marker: &mut bool,
                             item_cont_indent: &mut usize| {
        if !cur_spans.is_empty() {
            return;
        }
        let mut prefix = quote_gutter(quote_depth);
        if !list_stack.is_empty() {
            let depth_pad = "  ".repeat(list_stack.len().saturating_sub(1));
            if *item_needs_marker {
                *item_needs_marker = false;
                if !depth_pad.is_empty() {
                    prefix.push(Span::raw(depth_pad.clone()));
                }
                let marker = match list_stack.last_mut() {
                    Some(ListKind::Unordered) => "• ".to_string(),
                    Some(ListKind::Ordered(n)) => {
                        let s = format!("{n}. ");
                        *n += 1;
                        s
                    }
                    None => String::new(),
                };
                let marker_w = UnicodeWidthStr::width(marker.as_str());
                *item_cont_indent = depth_pad.len() + marker_w;
                prefix.push(Span::styled(
                    marker,
                    Style::default()
                        .fg(crate::theme::active().border)
                        .add_modifier(Modifier::BOLD),
                ));
                let mut cont = quote_gutter(quote_depth);
                cont.push(Span::raw(" ".repeat(*item_cont_indent)));
                *cur_cont_prefix = cont;
            } else {
                let pad = " ".repeat(*item_cont_indent);
                if !pad.is_empty() {
                    prefix.push(Span::raw(pad.clone()));
                }
                let mut cont = quote_gutter(quote_depth);
                if !pad.is_empty() {
                    cont.push(Span::raw(pad));
                }
                *cur_cont_prefix = cont;
            }
        } else {
            *cur_cont_prefix = prefix.clone();
        }
        cur_spans.extend(prefix);
    };

    for event in parser {
        if let Some(ref mut tbl) = table {
            match event {
                Event::Start(Tag::TableHead) => tbl.in_head = true,
                Event::End(TagEnd::TableHead) => {
                    if !tbl.current_row.is_empty() {
                        tbl.header_rows.push(std::mem::take(&mut tbl.current_row));
                    }
                    tbl.in_head = false;
                }
                Event::Start(Tag::TableRow) => tbl.current_row.clear(),
                Event::End(TagEnd::TableRow) => {
                    let row = std::mem::take(&mut tbl.current_row);
                    if tbl.in_head {
                        tbl.header_rows.push(row);
                    } else {
                        tbl.body_rows.push(row);
                    }
                }
                Event::Start(Tag::TableCell) => tbl.current_cell.clear(),
                Event::End(TagEnd::TableCell) => {
                    tbl.current_row.push(std::mem::take(&mut tbl.current_cell));
                }
                Event::Start(Tag::Strong) => {
                    let base = *style_stack.last().unwrap();
                    style_stack.push(
                        base.fg(crate::theme::active().text_strong)
                            .add_modifier(Modifier::BOLD),
                    );
                }
                Event::End(TagEnd::Strong) => {
                    if style_stack.len() > 1 {
                        style_stack.pop();
                    }
                }
                Event::Start(Tag::Emphasis) => {
                    let base = *style_stack.last().unwrap();
                    style_stack.push(base.add_modifier(Modifier::ITALIC));
                }
                Event::End(TagEnd::Emphasis) => {
                    if style_stack.len() > 1 {
                        style_stack.pop();
                    }
                }
                Event::Text(t) => {
                    let st = *style_stack.last().unwrap();
                    tbl.current_cell.push(Span::styled(t.into_string(), st));
                }
                Event::Code(c) => {
                    tbl.current_cell.push(Span::styled(
                        c.into_string(),
                        Style::default()
                            .fg(crate::theme::active().code_inline)
                            .bg(CODE_INLINE_BG),
                    ));
                }
                Event::End(TagEnd::Table) => {
                    let finished = table.take().unwrap();
                    ensure_blank_before(&mut out);
                    out.extend(finished.render());
                    out.push(StyledLine::blank());
                }
                _ => {}
            }
            continue;
        }

        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);
                ensure_blank_before(&mut out);
                in_heading = true;
                style_stack.push(heading_style(level));
            }
            Event::End(TagEnd::Heading(_)) => {
                flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);
                if style_stack.len() > 1 {
                    style_stack.pop();
                }
                in_heading = false;
                out.push(StyledLine::blank());
            }
            Event::Start(Tag::Paragraph) => {
                if list_stack.is_empty() && quote_depth == 0 {
                    // Paragraph spacing is handled on Paragraph end.
                }
            }
            Event::End(TagEnd::Paragraph) => {
                flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);
                if list_stack.is_empty() {
                    out.push(StyledLine::blank());
                }
            }
            Event::Start(Tag::BlockQuote(_)) => {
                flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);
                quote_depth += 1;
                let base = *style_stack.last().unwrap();
                style_stack.push(
                    base.fg(crate::theme::active().text_muted)
                        .add_modifier(Modifier::ITALIC),
                );
            }
            Event::End(TagEnd::BlockQuote(_)) => {
                flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);
                quote_depth = quote_depth.saturating_sub(1);
                if style_stack.len() > 1 {
                    style_stack.pop();
                }
                if quote_depth == 0 {
                    out.push(StyledLine::blank());
                }
            }
            Event::Start(Tag::List(start)) => {
                flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);
                list_stack.push(match start {
                    Some(n) => ListKind::Ordered(n),
                    None => ListKind::Unordered,
                });
            }
            Event::End(TagEnd::List(_)) => {
                flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);
                list_stack.pop();
                if list_stack.is_empty() {
                    item_cont_indent = 0;
                    out.push(StyledLine::blank());
                }
            }
            Event::Start(Tag::Item) => {
                flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);
                item_needs_marker = true;
            }
            Event::End(TagEnd::Item) => {
                flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);
                item_needs_marker = false;
            }
            Event::Start(Tag::CodeBlock(kind)) => {
                flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);
                ensure_blank_before(&mut out);
                in_code_block = true;
                code_buf.clear();
                code_lang = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().unwrap_or("").to_string()
                    }
                    CodeBlockKind::Indented => String::new(),
                };
            }
            Event::End(TagEnd::CodeBlock) => {
                in_code_block = false;
                out.extend(render_code_block(&code_lang, &code_buf, quote_depth));
                code_buf.clear();
                code_lang.clear();
                out.push(StyledLine::blank());
            }
            Event::Start(Tag::Table(alignments)) => {
                flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);
                table = Some(TableState::new(alignments));
            }
            Event::Start(Tag::Strong) => {
                let base = *style_stack.last().unwrap();
                let next = if in_heading {
                    base.add_modifier(Modifier::BOLD)
                } else {
                    base.fg(crate::theme::active().text_strong)
                        .add_modifier(Modifier::BOLD)
                };
                style_stack.push(next);
            }
            Event::End(TagEnd::Strong) => {
                if style_stack.len() > 1 {
                    style_stack.pop();
                }
            }
            Event::Start(Tag::Emphasis) => {
                let base = *style_stack.last().unwrap();
                style_stack.push(base.add_modifier(Modifier::ITALIC));
            }
            Event::End(TagEnd::Emphasis) => {
                if style_stack.len() > 1 {
                    style_stack.pop();
                }
            }
            Event::Start(Tag::Strikethrough) => {
                let base = *style_stack.last().unwrap();
                style_stack.push(
                    base.fg(crate::theme::active().divider)
                        .add_modifier(Modifier::CROSSED_OUT),
                );
            }
            Event::End(TagEnd::Strikethrough) => {
                if style_stack.len() > 1 {
                    style_stack.pop();
                }
            }
            Event::Start(Tag::Link { dest_url, .. }) => {
                let base = *style_stack.last().unwrap();
                style_stack.push(
                    base.fg(crate::theme::active().link)
                        .add_modifier(Modifier::UNDERLINED),
                );
                link_dest_stack.push(dest_url.into_string());
            }
            Event::End(TagEnd::Link) => {
                if style_stack.len() > 1 {
                    style_stack.pop();
                }
                if let Some(dest) = link_dest_stack.pop()
                    && !dest.is_empty()
                {
                    cur_spans.push(Span::styled(
                        format!(" ({dest})"),
                        Style::default().fg(crate::theme::active().divider),
                    ));
                }
            }
            Event::TaskListMarker(checked) => {
                start_line_prefix(
                    &mut cur_spans,
                    &mut cur_cont_prefix,
                    quote_depth,
                    &mut list_stack,
                    &mut item_needs_marker,
                    &mut item_cont_indent,
                );
                let (glyph, color) = if checked {
                    ("☑ ", crate::theme::active().notice_ok)
                } else {
                    ("☐ ", crate::theme::active().divider)
                };
                cur_spans.push(Span::styled(glyph, Style::default().fg(color)));
            }
            Event::Text(text) => {
                if in_code_block {
                    code_buf.push_str(&text);
                } else {
                    let st = *style_stack.last().unwrap();
                    for (idx, part) in text.split('\n').enumerate() {
                        if idx > 0 {
                            flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);
                        }
                        if part.is_empty() && idx > 0 {
                            continue;
                        }
                        start_line_prefix(
                            &mut cur_spans,
                            &mut cur_cont_prefix,
                            quote_depth,
                            &mut list_stack,
                            &mut item_needs_marker,
                            &mut item_cont_indent,
                        );
                        push_styled_text(&mut cur_spans, part, st, !in_heading);
                    }
                }
            }
            Event::Code(code) => {
                start_line_prefix(
                    &mut cur_spans,
                    &mut cur_cont_prefix,
                    quote_depth,
                    &mut list_stack,
                    &mut item_needs_marker,
                    &mut item_cont_indent,
                );
                cur_spans.push(Span::styled(
                    code.into_string(),
                    Style::default()
                        .fg(crate::theme::active().code_inline)
                        .bg(CODE_INLINE_BG),
                ));
            }
            Event::SoftBreak => {
                if in_code_block {
                    code_buf.push('\n');
                } else {
                    let st = *style_stack.last().unwrap();
                    cur_spans.push(Span::styled(" ", st));
                }
            }
            Event::HardBreak => {
                if in_code_block {
                    code_buf.push('\n');
                } else {
                    flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);
                }
            }
            Event::Rule => {
                flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);
                ensure_blank_before(&mut out);
                let mut spans = quote_gutter(quote_depth);
                spans.push(Span::styled(
                    "────────────────────────────────────────",
                    Style::default().fg(crate::theme::active().divider),
                ));
                out.push(StyledLine::raw_full_width(Line::from(spans)));
                out.push(StyledLine::blank());
            }
            _ => {}
        }
    }

    if in_code_block && !code_buf.is_empty() {
        out.extend(render_code_block(&code_lang, &code_buf, quote_depth));
    }
    flush_line(&mut out, &mut cur_spans, &cur_cont_prefix);

    // Trim trailing blank lines so entry spacing stays uniform.
    while out
        .last()
        .is_some_and(|l| l.line.spans.iter().all(|s| s.content.is_empty()))
    {
        out.pop();
    }

    out
}

fn push_chars_as_line(
    cells: &[(char, Style)],
    wrapped_lines: &mut Vec<Line<'static>>,
    plain_lines: &mut Vec<String>,
) {
    if cells.is_empty() {
        wrapped_lines.push(Line::from(""));
        plain_lines.push(String::new());
        return;
    }
    let mut spans: Vec<Span<'static>> = Vec::new();
    let mut plain = String::with_capacity(cells.len());
    let mut cur_style = cells[0].1;
    let mut cur_text = String::new();
    for &(ch, style) in cells {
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

fn flatten_spans(spans: &[Span<'static>]) -> Vec<(char, Style)> {
    let mut flat = Vec::new();
    for span in spans {
        let style = span.style;
        for ch in span.content.chars() {
            flat.push((ch, style));
        }
    }
    flat
}

fn char_width(ch: char) -> usize {
    UnicodeWidthChar::width(ch).unwrap_or(0)
}

/// Wrap styled logical lines to `pane_width`, honoring word boundaries, hanging indents,
/// and per-line max width caps while keeping `wrapped_plain` in 1-to-1 lockstep.
pub fn wrap_styled_lines(
    lines: &[StyledLine],
    pane_width: usize,
) -> (Vec<Line<'static>>, Vec<String>) {
    let pane_w = pane_width.max(1);
    let mut wrapped_lines = Vec::new();
    let mut plain_lines = Vec::new();

    for styled in lines {
        let max_w = styled
            .max_width
            .map(|cap| pane_w.min(cap))
            .unwrap_or(pane_w)
            .max(1);

        let flat = flatten_spans(&styled.line.spans);
        if flat.is_empty() {
            wrapped_lines.push(Line::from(""));
            plain_lines.push(String::new());
            continue;
        }

        let total_w: usize = flat.iter().map(|&(c, _)| char_width(c)).sum();
        if total_w <= max_w {
            push_chars_as_line(&flat, &mut wrapped_lines, &mut plain_lines);
            continue;
        }

        let cont_cells = flatten_spans(&styled.continuation_prefix);
        let cont_w: usize = cont_cells.iter().map(|&(c, _)| char_width(c)).sum();
        let use_cont = !cont_cells.is_empty() && cont_w < max_w;

        let mut idx = 0usize;
        let mut is_first = true;
        while idx < flat.len() {
            let mut row: Vec<(char, Style)> = Vec::new();
            let mut col = 0usize;
            if !is_first && use_cont {
                row.extend_from_slice(&cont_cells);
                col = cont_w;
            }
            let content_start_row_len = row.len();
            let mut seen_non_ws = false;
            let mut last_break: Option<(usize, usize)> = None; // (row_len_before_ws, next_idx_after_ws)
            let mut wrapped = false;

            while idx < flat.len() {
                let (ch, st) = flat[idx];
                let cw = char_width(ch);
                if col + cw > max_w && row.len() > content_start_row_len {
                    wrapped = true;
                    break;
                }
                if styled.word_wrap && ch.is_whitespace() {
                    if seen_non_ws {
                        let trim_len = row.len();
                        let mut next_i = idx + 1;
                        while next_i < flat.len() && flat[next_i].0.is_whitespace() {
                            next_i += 1;
                        }
                        last_break = Some((trim_len, next_i));
                    }
                } else {
                    seen_non_ws = true;
                }
                row.push((ch, st));
                col += cw;
                idx += 1;
            }

            if wrapped
                && styled.word_wrap
                && let Some((trim_len, next_i)) = last_break
            {
                row.truncate(trim_len);
                idx = next_i;
            }

            push_chars_as_line(&row, &mut wrapped_lines, &mut plain_lines);
            is_first = false;
        }
    }

    (wrapped_lines, plain_lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_strips_syntax_and_applies_styles() {
        let md = "## Heading\n\nHello **bold** and `code` text.\n\n- First item\n- Second item";
        let lines = render_markdown(md);
        let plain: Vec<String> = lines
            .iter()
            .map(|l| {
                l.line
                    .spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect();
        let joined = plain.join("\n");
        assert!(joined.contains("Heading"));
        assert!(!joined.contains("## "));
        assert!(joined.contains("Hello bold and code text."));
        assert!(!joined.contains("**bold**"));
        assert!(!joined.contains("`code`"));
        assert!(joined.contains("• First item"));
        assert!(joined.contains("• Second item"));
    }

    #[test]
    fn word_wrap_breaks_on_whitespace_and_keeps_hanging_indent() {
        let lines = render_markdown("- alpha beta gamma delta epsilon");
        let (wrapped, plain) = wrap_styled_lines(&lines, 18);
        assert_eq!(wrapped.len(), plain.len());
        assert!(plain.len() >= 2);
        // First line starts with `  • `, continuation aligns under `alpha` (`    `).
        assert!(plain[0].starts_with("  • alpha"));
        assert!(plain[1].starts_with("    "));
        // No word should be split in half.
        for p in &plain {
            assert!(!p.ends_with("alp"));
            assert!(!p.ends_with("gam"));
        }
    }

    #[test]
    fn fenced_code_block_renders_header_gutter_and_syntax_colors() {
        let md = "```rust\nfn main() { println!(\"hi\"); }\n```";
        let lines = render_markdown(md);
        assert!(lines.len() >= 3);
        let first: String = lines[0]
            .line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert!(first.contains("╭─ rust"));
        let code_line = &lines[1].line;
        assert!(
            code_line
                .spans
                .iter()
                .any(|s| matches!(s.style.fg, Some(Color::Rgb(_, _, _))))
        );
    }

    #[test]
    fn table_renders_aligned_box_borders() {
        let md = "| Col A | Col B |\n| --- | ---: |\n| foo | 42 |";
        let lines = render_markdown(md);
        let plain: Vec<String> = lines
            .iter()
            .map(|l| l.line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        assert!(plain.iter().any(|l| l.contains("┌") && l.contains("┬")));
        assert!(
            plain
                .iter()
                .any(|l| l.contains("Col A") && l.contains("Col B"))
        );
        assert!(plain.iter().any(|l| l.contains("foo") && l.contains("42")));
        assert!(plain.iter().any(|l| l.contains("└") && l.contains("┴")));
    }

    #[test]
    fn prose_width_is_capped_at_prose_max_width() {
        let long = "word ".repeat(40);
        let lines = render_markdown(&long);
        let (_wrapped, plain) = wrap_styled_lines(&lines, 180);
        assert!(plain.len() >= 2);
        for p in &plain {
            assert!(UnicodeWidthStr::width(p.as_str()) <= PROSE_MAX_WIDTH);
        }
    }

    #[test]
    fn parenthetical_citations_become_subscripts_and_references_section() {
        let md = "Only the header is styled (`crates/codebox-cli/src/tui.rs:2257-2265`). Zoom shortcuts live in (`crates/codebox-cli/src/tui.rs:2116-2126`, `3166-3262`).";
        let lines = render_markdown(md);
        let plain: Vec<String> = lines
            .iter()
            .map(|l| l.line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        let joined = plain.join("\n");
        assert!(joined.contains("Only the header is styled₁."), "{joined}");
        assert!(joined.contains("Zoom shortcuts live in₂,₃."), "{joined}");
        assert!(joined.contains("References"), "{joined}");
        assert!(
            joined.contains("₁ crates/codebox-cli/src/tui.rs:2257-2265"),
            "{joined}"
        );
        assert!(
            joined.contains("₂ crates/codebox-cli/src/tui.rs:2116-2126"),
            "{joined}"
        );
        assert!(
            joined.contains("₃ crates/codebox-cli/src/tui.rs:3166-3262"),
            "{joined}"
        );
    }

    #[test]
    fn inline_path_citations_keep_path_and_deduplicate_subscripts() {
        let md = "Added deps to `crates/codebox-cli/Cargo.toml:21-24` and verified `crates/codebox-cli/Cargo.toml:21-24`.";
        let lines = render_markdown(md);
        let plain: Vec<String> = lines
            .iter()
            .map(|l| l.line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        let joined = plain.join("\n");
        assert!(joined.contains("Added deps to crates/codebox-cli/Cargo.toml₁ and verified crates/codebox-cli/Cargo.toml₁."), "{joined}");
        assert!(
            joined.contains("₁ crates/codebox-cli/Cargo.toml:21-24"),
            "{joined}"
        );
        assert!(!joined.contains("₂"), "{joined}");
    }

    #[test]
    fn fenced_code_blocks_and_existing_references_are_preserved() {
        let md = "See parser₁.\n\n```rust\n// crates/codebox-cli/src/tui.rs:10\n```\n\n### References\n₁ `crates/codebox-cli/src/tui.rs:10`";
        let lines = render_markdown(md);
        let plain: Vec<String> = lines
            .iter()
            .map(|l| l.line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        let joined = plain.join("\n");
        assert!(
            joined.contains("// crates/codebox-cli/src/tui.rs:10"),
            "{joined}"
        );
        assert_eq!(joined.matches("References").count(), 1, "{joined}");
    }

    #[test]
    fn subscript_digits_get_distinct_accent_style() {
        let lines = render_markdown("Claim₁ and claim₂.");
        let body = &lines[0].line;
        assert!(
            body.spans.iter().any(|s| s.content.as_ref() == "₁"
                && s.style.fg == Some(crate::theme::active().subscript))
        );
    }
}
