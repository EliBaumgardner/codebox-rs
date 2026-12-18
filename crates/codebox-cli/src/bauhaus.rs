//! Over-the-top Bauhaus-themed kinetic working & thinking animation for the TUI.
//!
//! Draws a 20 FPS multi-act modernist poster stage inspired by Dessau Bauhaus
//! (Kandinsky's primary trinity, Moholy-Nagy's Light-Space Modulator, De Stijl
//! Neoplastic grids, and Schlemmer/Albers kinetic looms) using pure 24-bit RGB
//! ratatui `Line`s with zero external dependencies.

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

// Authentic Dessau Bauhaus primary & architectural palette.
const RED: Color = Color::Rgb(226, 48, 34);
const BLUE: Color = Color::Rgb(24, 92, 189);
const YELLOW: Color = Color::Rgb(244, 196, 26);
const CREAM: Color = Color::Rgb(242, 236, 221);
const CHARCOAL: Color = Color::Rgb(22, 22, 26);
const INK: Color = Color::Rgb(14, 14, 18);
const STEEL: Color = Color::Rgb(86, 84, 78);
const WARM_GRAY: Color = Color::Rgb(152, 146, 134);
const ORANGE: Color = Color::Rgb(238, 118, 34);
const DEEP_BLUE: Color = Color::Rgb(18, 42, 86);
const DEEP_RED: Color = Color::Rgb(108, 22, 18);
const DEEP_YELLOW: Color = Color::Rgb(118, 92, 14);

pub const BAUHAUS_ACT_COUNT: usize = 4;
pub const BAUHAUS_ACT_TICKS: usize = 96; // ~4.8s per act at 20 FPS
pub const BAUHAUS_WIPE_TICKS: usize = 8;
const ACT_TICKS: usize = BAUHAUS_ACT_TICKS;
const TRANSITION_TICKS: usize = BAUHAUS_WIPE_TICKS;
const CANVAS_HEIGHT: usize = 5;

const VERBS: &[&str] = &[
    "T H I N K I N G",
    "F O R M I N G",
    "C O M P U T I N G",
    "S Y N T H E S I Z I N G",
    "C O N S T R U C T I N G",
    "M O D U L A T I N G",
];

const ACT_NAMES: &[&str] = &[
    "ACT I · KANDINSKY",
    "ACT II · LICHT-RAUM",
    "ACT III · NEOPLASTIC",
    "ACT IV · TRIADIC",
];

#[derive(Clone, Copy, PartialEq, Eq)]
struct Cell {
    ch: char,
    fg: Color,
    bg: Color,
    bold: bool,
}

impl Cell {
    fn blank() -> Self {
        Self {
            ch: ' ',
            fg: STEEL,
            bg: CHARCOAL,
            bold: false,
        }
    }

    fn style(self) -> Style {
        let s = Style::default().fg(self.fg).bg(self.bg);
        if self.bold {
            s.add_modifier(Modifier::BOLD)
        } else {
            s
        }
    }
}

struct Canvas {
    width: usize,
    height: usize,
    cells: Vec<Cell>,
}

impl Canvas {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            cells: vec![Cell::blank(); width * height],
        }
    }

    fn set(&mut self, x: isize, y: isize, ch: char, fg: Color, bg: Color, bold: bool) {
        if x >= 0 && y >= 0 {
            let (ux, uy) = (x as usize, y as usize);
            if ux < self.width && uy < self.height {
                self.cells[uy * self.width + ux] = Cell { ch, fg, bg, bold };
            }
        }
    }

    fn fill_bg(&mut self, x: usize, y: usize, bg: Color) {
        if x < self.width && y < self.height {
            self.cells[y * self.width + x].bg = bg;
        }
    }

    fn to_lines(&self) -> Vec<Line<'static>> {
        let mut lines = Vec::with_capacity(self.height);
        for y in 0..self.height {
            let row = &self.cells[y * self.width..(y + 1) * self.width];
            let mut spans: Vec<Span<'static>> = Vec::new();
            let mut cur_style: Option<Style> = None;
            let mut buf = String::new();
            for cell in row {
                let st = cell.style();
                if cur_style == Some(st) {
                    buf.push(cell.ch);
                } else {
                    if !buf.is_empty() {
                        spans.push(Span::styled(std::mem::take(&mut buf), cur_style.unwrap()));
                    }
                    cur_style = Some(st);
                    buf.push(cell.ch);
                }
            }
            if !buf.is_empty() {
                spans.push(Span::styled(buf, cur_style.unwrap()));
            }
            lines.push(Line::from(spans));
        }
        lines
    }
}

/// Returns a cycling Bauhaus primary border color for the input box while busy.
pub fn busy_border_style(tick: usize) -> Style {
    let color = match (tick / 18) % 3 {
        0 => RED,
        1 => YELLOW,
        _ => BLUE,
    };
    Style::default().fg(color).add_modifier(Modifier::BOLD)
}

/// Renders a Bauhaus triad badge title for the input box while busy.
pub fn busy_input_title(tick: usize, line_badge: &str) -> Line<'static> {
    triad_input_title(tick, format!(" Input{line_badge} (working — Esc to stop) "))
}

/// Renders a Bauhaus triad badge title for the input box during `/bauhaus` showcase.
pub fn showcase_input_title(tick: usize, line_badge: &str, mode_label: &str) -> Line<'static> {
    triad_input_title(
        tick,
        format!(
            " Input{line_badge} (BAUHAUS {mode_label} — 1-4 acts · Space next · M view · Esc exit) "
        ),
    )
}

fn triad_input_title(tick: usize, suffix: String) -> Line<'static> {
    let active = (tick / 6) % 3;
    let sq = if active == 0 {
        Style::default()
            .fg(CREAM)
            .bg(RED)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(RED).add_modifier(Modifier::BOLD)
    };
    let tri = if active == 1 {
        Style::default()
            .fg(INK)
            .bg(YELLOW)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(YELLOW).add_modifier(Modifier::BOLD)
    };
    let cir = if active == 2 {
        Style::default()
            .fg(CREAM)
            .bg(BLUE)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(BLUE).add_modifier(Modifier::BOLD)
    };
    Line::from(vec![
        Span::raw(" "),
        Span::styled("■", sq),
        Span::styled("▲", tri),
        Span::styled("●", cir),
        Span::styled(
            suffix,
            Style::default().fg(CREAM).add_modifier(Modifier::BOLD),
        ),
    ])
}

/// Renders the full kinetic Bauhaus stage (or a compact frieze on narrow terminals).
pub fn render_bauhaus_stage(
    tick: usize,
    elapsed_secs: f32,
    busy_label: &str,
    inner_width: usize,
) -> Vec<Line<'static>> {
    let stage_width = inner_width.saturating_sub(2).clamp(24, 76);
    if stage_width < 38 {
        return render_compact_frieze(tick, elapsed_secs, busy_label, stage_width);
    }

    let act = (tick / ACT_TICKS) % 4;
    let act_tick = tick % ACT_TICKS;
    let verb = VERBS[(tick / 28) % VERBS.len()];
    let act_name = ACT_NAMES[act];

    let mut out = Vec::with_capacity(CANVAS_HEIGHT + 4);

    // 1. Bauhaus Poster Masthead Row
    out.push(render_masthead(
        tick,
        verb,
        act_name,
        elapsed_secs,
        stage_width,
    ));

    // 2. Sliding T-square architectural top rule
    out.push(render_bauhaus_rule(tick, stage_width, false));

    // 3. 5-row kinetic 2D geometric canvas
    let mut canvas = Canvas::new(stage_width, CANVAS_HEIGHT);
    match act {
        0 => draw_kandinsky_trinity(&mut canvas, tick),
        1 => draw_light_space_modulator(&mut canvas, tick),
        2 => draw_neoplastic_grid(&mut canvas, tick),
        _ => draw_triadic_loom(&mut canvas, tick),
    }
    if act_tick < TRANSITION_TICKS {
        apply_bauhaus_curtain(&mut canvas, act_tick, TRANSITION_TICKS);
    }
    out.extend(canvas.to_lines());

    // 4. Counter-sliding architectural bottom rule
    out.push(render_bauhaus_rule(tick, stage_width, true));

    // 5. Studio telemetry footer
    out.push(render_footer(tick, busy_label, stage_width));

    out
}

/// Renders a full-glory exhibition view for `/bauhaus`, scaling the 4 kinetic acts
/// to fill the available viewport width & height (or compact stage when `gallery_mode` is false).
pub fn render_bauhaus_exhibition(
    tick: usize,
    elapsed_secs: f32,
    act_override: Option<usize>,
    wipe_ticks_left: usize,
    inner_width: usize,
    inner_height: usize,
    gallery_mode: bool,
) -> Vec<Line<'static>> {
    let stage_width = if gallery_mode {
        inner_width.clamp(24, 120)
    } else {
        inner_width.saturating_sub(2).clamp(24, 76)
    };
    if stage_width < 38 {
        return render_compact_frieze(tick, elapsed_secs, "BAUHAUS EXHIBITION", stage_width);
    }

    let canvas_height = if gallery_mode {
        inner_height.saturating_sub(4).clamp(CANVAS_HEIGHT, 32)
    } else {
        CANVAS_HEIGHT
    };

    let act = act_override.unwrap_or((tick / ACT_TICKS) % BAUHAUS_ACT_COUNT) % BAUHAUS_ACT_COUNT;
    let act_tick = tick % ACT_TICKS;
    let verb = VERBS[(tick / 28) % VERBS.len()];
    let mode_tag = if act_override.is_some() {
        "LOCK"
    } else {
        "AUTO"
    };
    let act_label = format!("{} [{mode_tag}]", ACT_NAMES[act]);

    let mut out = Vec::with_capacity(canvas_height + 4);
    out.push(render_masthead(
        tick,
        verb,
        &act_label,
        elapsed_secs,
        stage_width,
    ));
    out.push(render_bauhaus_rule(tick, stage_width, false));

    let mut canvas = Canvas::new(stage_width, canvas_height);
    match act {
        0 => draw_kandinsky_trinity(&mut canvas, tick),
        1 => draw_light_space_modulator(&mut canvas, tick),
        2 => draw_neoplastic_grid(&mut canvas, tick),
        _ => draw_triadic_loom(&mut canvas, tick),
    }
    if wipe_ticks_left > 0 {
        let wipe_step = TRANSITION_TICKS.saturating_sub(wipe_ticks_left);
        apply_bauhaus_curtain(&mut canvas, wipe_step, TRANSITION_TICKS);
    } else if act_override.is_none() && act_tick < TRANSITION_TICKS {
        apply_bauhaus_curtain(&mut canvas, act_tick, TRANSITION_TICKS);
    }
    out.extend(canvas.to_lines());

    out.push(render_bauhaus_rule(tick, stage_width, true));
    let controls = if gallery_mode {
        "[1-4] Act · [Space] Next · [A] Auto · [M] Stage Size"
    } else {
        "[1-4] Act · [Space] Next · [A] Auto · [M] Full Gallery"
    };
    out.push(render_footer(tick, controls, stage_width));
    out
}

fn render_compact_frieze(
    tick: usize,
    elapsed_secs: f32,
    busy_label: &str,
    width: usize,
) -> Vec<Line<'static>> {
    let glyphs = [("■", RED), ("▲", YELLOW), ("●", BLUE), ("◆", CREAM)];
    let mut wave_spans = Vec::with_capacity(width);
    for x in 0..width {
        let phase = (x + tick / 2) % 8;
        if phase < 4 {
            let (g, c) = glyphs[phase];
            wave_spans.push(Span::styled(
                g,
                Style::default()
                    .fg(c)
                    .bg(CHARCOAL)
                    .add_modifier(Modifier::BOLD),
            ));
        } else {
            wave_spans.push(Span::styled("─", Style::default().fg(STEEL).bg(CHARCOAL)));
        }
    }
    let label: String = busy_label.chars().take(width.saturating_sub(12)).collect();
    vec![
        Line::from(vec![
            Span::styled(
                " ■ ",
                Style::default()
                    .fg(CREAM)
                    .bg(RED)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                " ▲ ",
                Style::default()
                    .fg(INK)
                    .bg(YELLOW)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                " ● ",
                Style::default()
                    .fg(CREAM)
                    .bg(BLUE)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(" BAUHAUS {elapsed_secs:04.1}s"),
                Style::default().fg(CREAM).add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(wave_spans),
        Line::from(Span::styled(
            format!(" {label} · Esc to stop"),
            Style::default().fg(WARM_GRAY),
        )),
    ]
}

fn render_masthead(
    tick: usize,
    verb: &str,
    act_name: &str,
    elapsed_secs: f32,
    width: usize,
) -> Line<'static> {
    let pulse = (tick / 5) % 3;
    let b0 = if pulse == 0 { " ◆ " } else { " ■ " };
    let b1 = if pulse == 1 { " ▼ " } else { " ▲ " };
    let b2 = if pulse == 2 { " ◉ " } else { " ● " };

    let left_text = format!(" {verb}");
    let right_text = format!("{act_name}  {elapsed_secs:04.1}s ");

    let used = 9 + left_text.chars().count() + right_text.chars().count();
    let (display_right, gap) = if used <= width {
        (right_text, width - used)
    } else {
        let short_right = format!("{elapsed_secs:04.1}s ");
        let short_used = 9 + left_text.chars().count() + short_right.chars().count();
        (short_right, width.saturating_sub(short_used))
    };

    Line::from(vec![
        Span::styled(
            b0,
            Style::default()
                .fg(CREAM)
                .bg(RED)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            b1,
            Style::default()
                .fg(INK)
                .bg(YELLOW)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            b2,
            Style::default()
                .fg(CREAM)
                .bg(BLUE)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(
            left_text,
            Style::default()
                .fg(CREAM)
                .bg(INK)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" ".repeat(gap), Style::default().bg(INK)),
        Span::styled(
            display_right,
            Style::default()
                .fg(WARM_GRAY)
                .bg(INK)
                .add_modifier(Modifier::BOLD),
        ),
    ])
}

fn render_bauhaus_rule(tick: usize, width: usize, reverse: bool) -> Line<'static> {
    let t = if reverse {
        width.saturating_sub((tick / 2) % width.max(1))
    } else {
        (tick / 2) % width.max(1)
    };
    let seg = (width / 7).max(3);
    let mut spans = Vec::new();
    let mut cur_color: Option<Color> = None;
    let mut buf = String::new();

    for x in 0..width {
        let d = (x + width - (t % width)) % width;
        let (ch, color) = if d < seg {
            ('━', RED)
        } else if d < seg * 2 {
            ('━', YELLOW)
        } else if d < seg * 3 {
            ('━', BLUE)
        } else if d == seg * 3 + 1 {
            ('╋', CREAM)
        } else if x % 8 == 0 {
            ('┿', WARM_GRAY)
        } else {
            ('─', STEEL)
        };
        if cur_color == Some(color) {
            buf.push(ch);
        } else {
            if !buf.is_empty() {
                spans.push(Span::styled(
                    std::mem::take(&mut buf),
                    Style::default().fg(cur_color.unwrap()).bg(INK),
                ));
            }
            cur_color = Some(color);
            buf.push(ch);
        }
    }
    if !buf.is_empty() {
        spans.push(Span::styled(
            buf,
            Style::default().fg(cur_color.unwrap()).bg(INK),
        ));
    }
    Line::from(spans)
}

fn render_footer(tick: usize, busy_label: &str, width: usize) -> Line<'static> {
    let beat = (tick / 4) % 4;
    let cadence = match beat {
        0 => "◆ ◇ ◇ ◇",
        1 => "◇ ◆ ◇ ◇",
        2 => "◇ ◇ ◆ ◇",
        _ => "◇ ◇ ◇ ◆",
    };
    let cadence_color = match beat {
        0 => RED,
        1 => YELLOW,
        2 => BLUE,
        _ => CREAM,
    };
    let right = format!(" {cadence}  Esc to stop ");
    let right_len = right.chars().count();
    let max_label = width.saturating_sub(right_len + 4);
    let mut label: String = busy_label.chars().take(max_label).collect();
    if busy_label.chars().count() > max_label && max_label > 1 {
        label.pop();
        label.push('…');
    }
    let left = format!(" ◢ {label}");
    let pad = width.saturating_sub(left.chars().count() + right_len);

    Line::from(vec![
        Span::styled(
            left,
            Style::default()
                .fg(CREAM)
                .bg(INK)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled(" ".repeat(pad), Style::default().bg(INK)),
        Span::styled(
            format!(" {cadence}"),
            Style::default()
                .fg(cadence_color)
                .bg(INK)
                .add_modifier(Modifier::BOLD),
        ),
        Span::styled("  Esc to stop ", Style::default().fg(WARM_GRAY).bg(INK)),
    ])
}

/// ACT I: Kandinsky's Primary Form Trinity — Red Square, Yellow Triangle, Blue Circle
/// dancing in Lissajous choreography with live architectural drafting crosshairs.
fn draw_kandinsky_trinity(canvas: &mut Canvas, tick: usize) {
    let w = canvas.width as f64;
    let h = canvas.height as f64;
    let t = tick as f64 * 0.14;

    // Subtle Bauhaus blueprint drafting grid
    let mid_y = canvas.height / 2;
    for y in 0..canvas.height {
        for x in 0..canvas.width {
            let ch = if x % 10 == 0 && y == mid_y {
                '┼'
            } else if x % 10 == 0 {
                '┆'
            } else if y == mid_y && x % 2 == 0 {
                '·'
            } else {
                ' '
            };
            canvas.set(x as isize, y as isize, ch, STEEL, CHARCOAL, false);
        }
    }

    // Harmonic orbital positions for the 3 primary bodies
    let red_x = ((0.5 + 0.38 * (t * 0.95).sin()) * (w - 6.0) + 3.0).round() as isize;
    let red_y = ((0.5 + 0.42 * (t * 1.9).sin()) * (h - 1.0)).round() as isize;

    let yel_x = ((0.5 + 0.40 * (t * 1.15 + 2.1).cos()) * (w - 6.0) + 3.0).round() as isize;
    let yel_y = ((0.5 + 0.44 * (t * 0.85 + 0.7).sin()) * (h - 1.0)).round() as isize;

    let blu_x = ((0.5 + 0.36 * (t * 0.75 + 4.2).sin()) * (w - 6.0) + 3.0).round() as isize;
    let blu_y = ((0.5 + 0.42 * (t * 1.45 + 1.4).cos()) * (h - 1.0)).round() as isize;

    // Live drafting axis locked onto the active focal shape
    let (fx, fy, fcol) = match (tick / 16) % 3 {
        0 => (red_x, red_y, DEEP_RED),
        1 => (yel_x, yel_y, DEEP_YELLOW),
        _ => (blu_x, blu_y, DEEP_BLUE),
    };
    for x in 0..canvas.width as isize {
        canvas.set(x, fy, '─', WARM_GRAY, fcol, false);
    }
    for y in 0..canvas.height as isize {
        canvas.set(fx, y, '│', WARM_GRAY, fcol, false);
    }
    canvas.set(fx, fy, '┼', CREAM, fcol, true);

    // Ghost trails (2 steps behind)
    for step in 1..=2 {
        let pt = t - step as f64 * 0.24;
        let rx = ((0.5 + 0.38 * (pt * 0.95).sin()) * (w - 6.0) + 3.0).round() as isize;
        let ry = ((0.5 + 0.42 * (pt * 1.9).sin()) * (h - 1.0)).round() as isize;
        canvas.set(
            rx,
            ry,
            if step == 1 { '▫' } else { '·' },
            RED,
            CHARCOAL,
            false,
        );

        let yx = ((0.5 + 0.40 * (pt * 1.15 + 2.1).cos()) * (w - 6.0) + 3.0).round() as isize;
        let yy = ((0.5 + 0.44 * (pt * 0.85 + 0.7).sin()) * (h - 1.0)).round() as isize;
        canvas.set(
            yx,
            yy,
            if step == 1 { '△' } else { '·' },
            YELLOW,
            CHARCOAL,
            false,
        );

        let bx = ((0.5 + 0.36 * (pt * 0.75 + 4.2).sin()) * (w - 6.0) + 3.0).round() as isize;
        let by = ((0.5 + 0.42 * (pt * 1.45 + 1.4).cos()) * (h - 1.0)).round() as isize;
        canvas.set(
            bx,
            by,
            if step == 1 { '○' } else { '·' },
            BLUE,
            CHARCOAL,
            false,
        );
    }

    // Primary Body 1: Signal Red Square (monolith scales up in tall gallery view)
    let tall = canvas.height >= 9;
    let sq_rx: isize = if tall { 2 } else { 1 };
    let sq_ry: isize = if tall { 1 } else { 0 };
    for dy in -sq_ry..=1 {
        for dx in -sq_rx..=sq_rx {
            let ch = if dx == 0 && dy == 0 { '■' } else { '█' };
            canvas.set(
                red_x + dx,
                (red_y + dy).clamp(0, canvas.height as isize - 1),
                ch,
                RED,
                DEEP_RED,
                true,
            );
        }
    }

    // Primary Body 2: Cadmium Yellow Triangle (apex + bevel base, monumental in gallery view)
    if tall {
        canvas.set(yel_x, (yel_y - 2).max(0), '▲', YELLOW, CHARCOAL, true);
        canvas.set(yel_x - 1, (yel_y - 1).max(0), '◢', YELLOW, CHARCOAL, true);
        canvas.set(yel_x, (yel_y - 1).max(0), '█', YELLOW, DEEP_YELLOW, true);
        canvas.set(yel_x + 1, (yel_y - 1).max(0), '◣', YELLOW, CHARCOAL, true);
        canvas.set(yel_x - 2, yel_y, '◢', YELLOW, CHARCOAL, true);
        for dx in -1..=1 {
            canvas.set(yel_x + dx, yel_y, '█', YELLOW, DEEP_YELLOW, true);
        }
        canvas.set(yel_x + 2, yel_y, '◣', YELLOW, CHARCOAL, true);
    } else {
        canvas.set(yel_x, (yel_y - 1).max(0), '▲', YELLOW, CHARCOAL, true);
        canvas.set(yel_x - 1, yel_y, '◢', YELLOW, CHARCOAL, true);
        canvas.set(yel_x, yel_y, '█', YELLOW, DEEP_YELLOW, true);
        canvas.set(yel_x + 1, yel_y, '◣', YELLOW, CHARCOAL, true);
    }

    // Primary Body 3: Ultramarine Circle (luminous orb with cream core)
    canvas.set(blu_x - 1, blu_y, '◖', BLUE, CHARCOAL, true);
    canvas.set(blu_x, blu_y, '●', CREAM, BLUE, true);
    canvas.set(blu_x + 1, blu_y, '◗', BLUE, CHARCOAL, true);
    if blu_y > 0 {
        canvas.set(blu_x, blu_y - 1, '▀', BLUE, CHARCOAL, false);
    }
    if blu_y + 1 < canvas.height as isize {
        canvas.set(blu_x, blu_y + 1, '▄', BLUE, CHARCOAL, false);
    }
}

/// ACT II: Moholy-Nagy Light-Space Modulator (Licht-Raum-Modulator)
/// Counter-rotating volumetric primary light beams with interference sparks.
fn draw_light_space_modulator(canvas: &mut Canvas, tick: usize) {
    let w = canvas.width as f64;
    let h = canvas.height as f64;
    let t = tick as f64 * 0.16;

    let hub1_x = w * 0.30 + (t * 0.5).sin() * 4.0;
    let hub1_y = h * 0.5;
    let hub2_x = w * 0.72 + (t * 0.4 + 1.5).cos() * 4.0;
    let hub2_y = h * 0.5;

    for y in 0..canvas.height {
        for x in 0..canvas.width {
            let xf = x as f64;
            let yf = y as f64;

            // Aspect-corrected polar angles from dual rotating hubs
            let dx1 = (xf - hub1_x) * 0.45;
            let dy1 = yf - hub1_y;
            let dist1 = (dx1 * dx1 + dy1 * dy1).sqrt();
            let ang1 = dy1.atan2(dx1);

            let dx2 = (xf - hub2_x) * 0.45;
            let dy2 = yf - hub2_y;
            let dist2 = (dx2 * dx2 + dy2 * dy2).sqrt();
            let ang2 = dy2.atan2(dx2);

            let beam_r = ((ang1 * 2.0 - t * 1.4).cos()).max(0.0);
            let beam_y = ((ang2 * 2.0 + t * 1.1).cos()).max(0.0);
            let beam_b = (((ang1 - ang2) * 1.5 + t * 0.9).sin()).max(0.0);

            let r_on = beam_r > 0.78;
            let y_on = beam_y > 0.78;
            let b_on = beam_b > 0.80;
            let hits = (r_on as u8) + (y_on as u8) + (b_on as u8);

            if dist1 < 1.15 || dist2 < 1.15 {
                let hub_col = if dist1 < 1.15 { RED } else { BLUE };
                canvas.set(x as isize, y as isize, '◉', CREAM, hub_col, true);
            } else if hits >= 2 {
                let spark = if (x + y + tick).is_multiple_of(2) {
                    '✦'
                } else {
                    '◈'
                };
                let bg = if r_on && y_on {
                    ORANGE
                } else if y_on && b_on {
                    BLUE
                } else {
                    RED
                };
                canvas.set(x as isize, y as isize, spark, CREAM, bg, true);
            } else if r_on {
                let ch = if beam_r > 0.92 { '▓' } else { '▒' };
                canvas.set(x as isize, y as isize, ch, RED, DEEP_RED, true);
            } else if y_on {
                let ch = if beam_y > 0.92 { '▓' } else { '▒' };
                canvas.set(x as isize, y as isize, ch, YELLOW, DEEP_YELLOW, true);
            } else if b_on {
                let ch = if beam_b > 0.92 { '▓' } else { '▒' };
                canvas.set(x as isize, y as isize, ch, BLUE, DEEP_BLUE, true);
            } else if (dist1 - 3.2).abs() < 0.35 || (dist2 - 3.2).abs() < 0.35 {
                canvas.set(x as isize, y as isize, '·', WARM_GRAY, CHARCOAL, false);
            } else {
                canvas.set(x as isize, y as isize, ' ', STEEL, CHARCOAL, false);
            }
        }
    }
}

/// ACT III: Neoplastic / De Stijl Living Grid
/// Sliding structural mullions dividing breathing Red, Blue, Yellow & Cream planes.
fn draw_neoplastic_grid(canvas: &mut Canvas, tick: usize) {
    let w = canvas.width;
    let h = canvas.height;
    let t = tick as f64 * 0.09;

    let v1 = ((w as f64 * (0.24 + 0.09 * t.sin())).round() as usize).clamp(4, w / 2 - 2);
    let v2 = ((w as f64 * (0.55 + 0.10 * (t * 0.8 + 1.3).cos())).round() as usize)
        .clamp(v1 + 4, w.saturating_sub(8));
    let v3 = ((w as f64 * (0.82 + 0.06 * (t * 1.2 + 2.5).sin())).round() as usize)
        .clamp(v2 + 3, w.saturating_sub(3));
    let h1 = if h <= 5 {
        if (t * 0.7).sin() > 0.0 { 2 } else { 1 }
    } else {
        ((h as f64 * (0.34 + 0.10 * (t * 0.7).sin())).round() as usize)
            .clamp(1, h.saturating_sub(3))
    };
    let h2 = if h <= 5 {
        if (t * 0.55 + 1.0).cos() > 0.0 { 3 } else { 4 }
    } else {
        ((h as f64 * (0.68 + 0.10 * (t * 0.55 + 1.0).cos())).round() as usize)
            .clamp(h1 + 2, h.saturating_sub(1))
    };

    let phase = (tick / 16) % 4;

    for y in 0..h {
        for x in 0..w {
            let on_v = x == v1 || x == v2 || x == v3;
            let on_h = y == h1 || y == h2;

            if on_v && on_h {
                canvas.set(x as isize, y as isize, '╋', INK, INK, true);
                continue;
            } else if on_v {
                canvas.set(x as isize, y as isize, '┃', INK, INK, true);
                continue;
            } else if on_h {
                canvas.set(x as isize, y as isize, '━', INK, INK, true);
                continue;
            }

            let col_idx = if x < v1 {
                0
            } else if x < v2 {
                1
            } else if x < v3 {
                2
            } else {
                3
            };
            let row_idx = if y < h1 {
                0
            } else if y < h2 {
                1
            } else {
                2
            };

            let cell_id = (row_idx * 4 + col_idx + phase) % 12;
            let (bg, accent_ch, accent_fg) = match cell_id {
                0 | 7 => (RED, '▪', CREAM),
                2 | 9 => (BLUE, '●', CREAM),
                4 | 11 => (YELLOW, '▲', INK),
                1 | 6 => (CREAM, ' ', INK),
                _ => (CHARCOAL, ' ', STEEL),
            };
            canvas.fill_bg(x, y, bg);
            // Place a subtle modernist geometric hallmark in the corner of colored planes
            let is_corner = (x == 1 || x == v1 + 1 || x == v2 + 1 || x == v3 + 1)
                && (y == 0 || y == h1 + 1 || y == h2 + 1);
            if is_corner && accent_ch != ' ' {
                canvas.set(x as isize, y as isize, accent_ch, accent_fg, bg, true);
            } else {
                canvas.set(x as isize, y as isize, ' ', accent_fg, bg, false);
            }
        }
    }
}

/// ACT IV: Schlemmer Triadic Pendulum & Anni Albers Bauhaus Loom
/// Interlocking primary-color harmonic waves weaving across a geometric textile.
fn draw_triadic_loom(canvas: &mut Canvas, tick: usize) {
    let w = canvas.width;
    let h = canvas.height;
    let t = tick as f64 * 0.22;

    // Loom warp threads & marching diagonal chevron trim
    for y in 0..h {
        for x in 0..w {
            if y == 0 || y + 1 == h {
                let march = if y == 0 {
                    (x + tick / 2) % 6
                } else {
                    (x + 600 - tick / 2) % 6
                };
                let (ch, fg) = match march {
                    0 => ('◢', RED),
                    1 => ('█', YELLOW),
                    2 => ('◣', BLUE),
                    _ => ('─', STEEL),
                };
                canvas.set(x as isize, y as isize, ch, fg, CHARCOAL, march < 3);
            } else if x % 4 == 0 {
                canvas.set(x as isize, y as isize, '┊', STEEL, CHARCOAL, false);
            } else {
                canvas.set(x as isize, y as isize, ' ', STEEL, CHARCOAL, false);
            }
        }
    }

    // Three phase-shifted harmonic pendulum waves (auto-scaled to canvas height)
    let mid = (h.saturating_sub(1)) as f64 * 0.5;
    let amp = (mid - 0.15).max(1.0);
    for x in 0..w {
        let xf = x as f64 * 0.28;
        let y_red = ((mid + amp * (xf - t).sin()).round() as isize).clamp(0, (h - 1) as isize);
        let y_yel = ((mid + amp * (xf * 1.15 - t * 1.2 + 2.09).sin()).round() as isize)
            .clamp(0, (h - 1) as isize);
        let y_blu = ((mid + amp * (xf * 0.9 - t * 0.85 + 4.18).sin()).round() as isize)
            .clamp(0, (h - 1) as isize);

        canvas.set(x as isize, y_blu, '●', BLUE, DEEP_BLUE, true);
        canvas.set(x as isize, y_yel, '▲', YELLOW, CHARCOAL, true);
        canvas.set(x as isize, y_red, '■', RED, DEEP_RED, true);

        // Where two waves coincide, ignite a Cream Bauhaus diamond node
        if y_red == y_yel || y_yel == y_blu || y_red == y_blu {
            let iy = if y_red == y_yel || y_red == y_blu {
                y_red
            } else {
                y_yel
            };
            canvas.set(x as isize, iy, '◆', CREAM, ORANGE, true);
        }
    }
}

/// Crisp diagonal Bauhaus curtain wipe when switching between acts.
fn apply_bauhaus_curtain(canvas: &mut Canvas, act_tick: usize, total: usize) {
    let progress = (act_tick + 1) as f64 / total as f64;
    let sweep = (progress * (canvas.width + canvas.height * 2) as f64) as isize;
    for y in 0..canvas.height as isize {
        for x in 0..canvas.width as isize {
            let diag = x + y * 2;
            let delta = diag - sweep;
            if (0..=1).contains(&delta) {
                canvas.set(x, y, '█', RED, RED, true);
            } else if (2..=3).contains(&delta) {
                canvas.set(x, y, '█', YELLOW, YELLOW, true);
            } else if (4..=5).contains(&delta) {
                canvas.set(x, y, '█', BLUE, BLUE, true);
            } else if delta == 6 {
                canvas.set(x, y, '▌', CREAM, INK, true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain_text(lines: &[Line<'static>]) -> String {
        lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn all_four_acts_render_and_animate_distinctly() {
        let mut act_renders = Vec::new();
        for (act, act_name) in ACT_NAMES.iter().enumerate().take(4) {
            let t0 = act * ACT_TICKS + 12;
            let t1 = t0 + 5;
            let lines_a = render_bauhaus_stage(t0, 2.5, "bridge (gemini-4-neon)", 80);
            let lines_b = render_bauhaus_stage(t1, 2.8, "bridge (gemini-4-neon)", 80);
            assert_eq!(lines_a.len(), CANVAS_HEIGHT + 4);
            let text_a = plain_text(&lines_a);
            let text_b = plain_text(&lines_b);
            assert!(text_a.contains(act_name));
            assert!(text_a.contains("bridge (gemini-4-neon)"));
            assert_ne!(text_a, text_b, "act {act} should animate between ticks");
            act_renders.push(text_a);
        }
        for i in 0..act_renders.len() {
            for j in (i + 1)..act_renders.len() {
                assert_ne!(act_renders[i], act_renders[j]);
            }
        }
    }

    #[test]
    fn compact_frieze_renders_cleanly_on_narrow_width() {
        let lines = render_bauhaus_stage(7, 1.4, "anthropic (claude)", 30);
        assert_eq!(lines.len(), 3);
        let text = plain_text(&lines);
        assert!(text.contains("BAUHAUS"));
        assert!(text.contains("Esc to stop"));
    }

    #[test]
    fn input_border_and_title_cycle_bauhaus_triad() {
        let s0 = busy_border_style(0);
        let s1 = busy_border_style(18);
        let s2 = busy_border_style(36);
        assert_eq!(s0.fg, Some(RED));
        assert_eq!(s1.fg, Some(YELLOW));
        assert_eq!(s2.fg, Some(BLUE));

        let title = busy_input_title(0, " [1/2]");
        let flat: String = title.spans.iter().map(|s| s.content.as_ref()).collect();
        assert!(flat.contains("■▲●"));
        assert!(flat.contains("Esc to stop"));
    }

    #[test]
    fn exhibition_scales_to_full_viewport_and_locks_acts() {
        let lines = render_bauhaus_exhibition(14, 3.2, Some(2), 0, 100, 22, true);
        assert_eq!(lines.len(), 22);
        let text = plain_text(&lines);
        assert!(text.contains("ACT III · NEOPLASTIC [LOCK]"));
        assert!(text.contains("[1-4] Act"));
    }
}
