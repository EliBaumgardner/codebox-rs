//! The original ANSI-16 look, kept so it is one `/theme classic` away.

use super::Theme;
use ratatui::style::Color;

pub static THEME: Theme = Theme {
    name: "classic",
    description: "Original ANSI colors (cyan borders, green agent, red user)",

    tag_user: Color::Red,
    tag_agent: Color::Green,
    tag_system: Color::Yellow,
    tag_error: Color::Red,

    text_muted: Color::Gray,
    text_error: Color::LightRed,
    text_strong: Color::White,

    divider: Color::DarkGray,
    border: Color::Cyan,
    select_bg: Color::Blue,
    select_fg: Color::White,
    scrollbar_track: Color::DarkGray,
    scrollbar_thumb: Color::White,

    notice_warn: Color::Yellow,
    notice_ok: Color::Green,
    notice_reload: Color::Magenta,

    popup_sel: Color::Cyan,
    popup_cmd: Color::White,
    popup_desc_sel: Color::Gray,
    popup_desc: Color::DarkGray,

    accent: Color::LightCyan,
    ctx_warn: Color::Yellow,
    ctx_hot: Color::LightRed,
    usage_value: Color::LightGreen,

    heading: [
        Color::LightCyan,
        Color::LightCyan,
        Color::Yellow,
        Color::LightBlue,
    ],
    link: Color::LightBlue,
    code_inline: Color::LightYellow,
    subscript: Color::LightRed,
    syntax_theme: "base16-ocean.dark",
};
