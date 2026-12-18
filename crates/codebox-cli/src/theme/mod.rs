//! Modular UI themes for the TUI.
//!
//! A [`Theme`] is a flat table of *semantic* color roles ("user tag", "divider", "heading 1")
//! rather than raw colors, so renderers ask for what a thing *is* and each theme decides how it
//! looks. Every theme lives in its own file in this directory and is listed once in [`THEMES`];
//! adding a theme is one new file plus one registry line.
//!
//! The active theme is a process-wide index so deep renderers (markdown, tables, code blocks) can
//! read it without every function threading a parameter. Switching is a single atomic store;
//! callers that cache rendered lines must invalidate those caches after [`set_active`].

mod bauhaus;
mod classic;

use ratatui::style::Color;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Semantic color roles used across the TUI. Add a role here, then fill it in for every theme.
#[derive(Debug)]
pub struct Theme {
    pub name: &'static str,
    pub description: &'static str,

    // Transcript entry tags.
    pub tag_user: Color,
    pub tag_agent: Color,
    pub tag_system: Color,
    pub tag_error: Color,

    // Text.
    pub text_muted: Color,
    pub text_error: Color,
    pub text_strong: Color,

    // Chrome.
    pub divider: Color,
    pub border: Color,
    pub select_bg: Color,
    pub select_fg: Color,
    pub scrollbar_track: Color,
    pub scrollbar_thumb: Color,

    // Footer notices.
    pub notice_warn: Color,
    pub notice_ok: Color,
    pub notice_reload: Color,

    // Command palette popup.
    pub popup_sel: Color,
    pub popup_cmd: Color,
    pub popup_desc_sel: Color,
    pub popup_desc: Color,

    // Token / context header.
    pub accent: Color,
    pub ctx_warn: Color,
    pub ctx_hot: Color,
    pub usage_value: Color,

    // Markdown.
    pub heading: [Color; 4],
    pub link: Color,
    pub code_inline: Color,
    pub subscript: Color,
    /// Name of a syntect built-in theme used for fenced code blocks.
    pub syntax_theme: &'static str,
}

/// Every available theme. The first entry is the default.
static THEMES: &[&Theme] = &[&bauhaus::THEME, &classic::THEME];

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// The theme currently in effect.
pub fn active() -> &'static Theme {
    THEMES[ACTIVE.load(Ordering::Relaxed) % THEMES.len()]
}

/// All registered themes, default first.
pub fn all() -> &'static [&'static Theme] {
    THEMES
}

/// Registry index of the theme with this (case-insensitive, trimmed) name.
fn position(name: &str) -> Option<usize> {
    let name = name.trim();
    THEMES
        .iter()
        .position(|t| t.name.eq_ignore_ascii_case(name))
}

/// Make the named theme active. Returns the theme, or an error listing the valid names.
pub fn set_active(name: &str) -> Result<&'static Theme, String> {
    let name = name.trim();
    match position(name) {
        Some(idx) => {
            ACTIVE.store(idx, Ordering::Relaxed);
            Ok(THEMES[idx])
        }
        None => Err(format!(
            "Unknown theme `{name}`. Available: {}",
            THEMES.iter().map(|t| t.name).collect::<Vec<_>>().join(", ")
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_names_are_unique_and_lowercase() {
        for (i, a) in all().iter().enumerate() {
            assert_eq!(a.name, a.name.to_ascii_lowercase());
            for b in &all()[i + 1..] {
                assert_ne!(a.name, b.name, "duplicate theme name");
            }
        }
    }

    #[test]
    fn lookup_is_case_insensitive_trimmed_and_rejects_unknown() {
        assert_eq!(position("BAUHAUS"), Some(0));
        assert_eq!(position(" classic "), Some(1));
        assert_eq!(position("nope"), None);
    }

    #[test]
    fn unknown_theme_error_lists_choices() {
        let err = set_active("nope").unwrap_err();
        assert!(err.contains("bauhaus") && err.contains("classic"), "{err}");
    }

    #[test]
    fn default_theme_is_first_registered() {
        assert_eq!(all()[0].name, "bauhaus");
    }
}
