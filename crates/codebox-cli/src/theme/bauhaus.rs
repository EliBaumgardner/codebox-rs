//! Light Bauhaus: neutral cream/gray text with the Dessau primaries used sparingly as accents.
//!
//! The palette matches the animation module (`crate::bauhaus`), but text-bearing roles use lifted
//! tints of red and blue so they stay readable on dark terminals.

use super::Theme;
use ratatui::style::Color;

const RED: Color = Color::Rgb(226, 48, 34);
const SOFT_RED: Color = Color::Rgb(232, 112, 98);
const YELLOW: Color = Color::Rgb(244, 196, 26);
const SOFT_BLUE: Color = Color::Rgb(112, 160, 232);
const BLUE: Color = Color::Rgb(24, 92, 189);
const ORANGE: Color = Color::Rgb(238, 118, 34);
const CREAM: Color = Color::Rgb(242, 236, 221);
const WARM_GRAY: Color = Color::Rgb(152, 146, 134);
const STEEL: Color = Color::Rgb(96, 93, 86);
const PALE_YELLOW: Color = Color::Rgb(236, 210, 128);

pub static THEME: Theme = Theme {
    name: "bauhaus",
    description: "Light Bauhaus: cream text, primary-color accents (default)",

    tag_user: RED,
    tag_agent: SOFT_BLUE,
    tag_system: YELLOW,
    tag_error: RED,

    text_muted: WARM_GRAY,
    text_error: SOFT_RED,
    text_strong: CREAM,

    divider: BLUE,
    border: WARM_GRAY,
    select_bg: BLUE,
    select_fg: CREAM,
    scrollbar_track: STEEL,
    scrollbar_thumb: CREAM,

    notice_warn: YELLOW,
    notice_ok: SOFT_BLUE,
    notice_reload: ORANGE,

    popup_sel: YELLOW,
    popup_cmd: CREAM,
    popup_desc_sel: WARM_GRAY,
    popup_desc: STEEL,

    accent: SOFT_BLUE,
    ctx_warn: YELLOW,
    ctx_hot: SOFT_RED,
    usage_value: SOFT_BLUE,

    heading: [YELLOW, CREAM, SOFT_RED, SOFT_BLUE],
    link: SOFT_BLUE,
    code_inline: PALE_YELLOW,
    subscript: SOFT_RED,
    syntax_theme: "base16-eighties.dark",
};
