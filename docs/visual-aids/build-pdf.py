#!/usr/bin/env python3
"""Builds an interactive, clickable 8-page Swiss-editorial architecture PDF for the Rust + Harbor/GEPA
migration with zero external dependencies.

How to maintain:
  1. Update the DATA sections below (goals, decisions, layer specs, Harbor/GEPA/RL training, Phases 0-4).
  2. Run: python3 build-pdf.py  (or ./build-pdf.sh)
  3. Open architecture-docs.pdf in macOS Preview, Safari, Chrome, or Acrobat.
     Every subsystem box on Page 1 and every top navigation tab is clickable.
"""

from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path

PAGE_W = 792.0  # 11 in landscape
PAGE_H = 612.0  # 8.5 in landscape
MARGIN_X = 34.0
MARGIN_Y = 28.0
CONTENT_W = PAGE_W - 2 * MARGIN_X

# Muted Swiss editorial print palette (RGB 0..1)
C_WHITE = (1.0, 1.0, 1.0)
C_PAPER = (0.973, 0.969, 0.957)
C_INK = (0.094, 0.094, 0.106)
C_MUTED = (0.34, 0.34, 0.38)
C_RULE = (0.82, 0.82, 0.84)
C_STRONG = (0.16, 0.16, 0.18)

C_L1_BG = (0.933, 0.953, 0.973)
C_L1_INK = (0.118, 0.227, 0.373)

C_L2_BG = (0.965, 0.945, 0.910)
C_L2_INK = (0.486, 0.290, 0.059)

C_L3_BG = (0.929, 0.957, 0.937)
C_L3_INK = (0.106, 0.302, 0.212)

C_L4_BG = (0.949, 0.937, 0.969)
C_L4_INK = (0.275, 0.196, 0.400)

C_WARN_BG = (0.992, 0.949, 0.957)
C_WARN_INK = (0.533, 0.075, 0.216)

LAST_UPDATED = "2026-12-05"
STATUS_LABEL = "Phase 0 Rust + Harbor/GEPA Blueprint Finalized - Ready for Phase 1 codebox-rs Spike"

NAV_TABS = [
    ("p.2 Goals", 1),
    ("p.3 Harness", 2),
    ("p.4 Runtime", 3),
    ("p.5 Backend", 4),
    ("p.6 Harbor", 5),
    ("p.7 Train", 6),
    ("p.8 Roadmap", 7),
]


def pdf_escape(text: str) -> str:
    safe = (
        text.replace("\u2014", "--")
        .replace("\u2013", "-")
        .replace("\u2018", "'")
        .replace("\u2019", "'")
        .replace("\u201c", '"')
        .replace("\u201d", '"')
        .replace("\u2192", "->")
        .replace("\u2190", "<-")
        .replace("\u00b7", "|")
    )
    out = []
    for ch in safe:
        if ch in ("\\", "(", ")"):
            out.append("\\" + ch)
        elif 32 <= ord(ch) <= 126:
            out.append(ch)
        else:
            out.append(" ")
    return "".join(out)


def char_width_factor(font: str) -> float:
    if font in ("F3", "F4"):
        return 0.60
    if font == "F2":
        return 0.54
    return 0.51


def est_width(text: str, font: str, size: float) -> float:
    return len(text) * size * char_width_factor(font)


def wrap_text(text: str, font: str, size: float, max_w: float) -> list[str]:
    words = text.split()
    if not words:
        return [""]
    lines: list[str] = []
    cur = words[0]
    for w in words[1:]:
        cand = cur + " " + w
        if est_width(cand, font, size) <= max_w:
            cur = cand
        else:
            lines.append(cur)
            cur = w
    lines.append(cur)
    return lines


@dataclass
class LinkAnnot:
    rect: tuple[float, float, float, float]
    target_page_idx: int


@dataclass
class PageCanvas:
    title: str
    ops: list[str] = field(default_factory=list)
    links: list[LinkAnnot] = field(default_factory=list)

    def _y(self, y_top: float) -> float:
        return PAGE_H - y_top

    def rect(
        self,
        x: float,
        y_top: float,
        w: float,
        h: float,
        fill: tuple[float, float, float] | None = None,
        stroke: tuple[float, float, float] | None = None,
        lw: float = 0.8,
        dashed: bool = False,
    ) -> None:
        y = self._y(y_top + h)
        self.ops.append("q")
        if fill is not None:
            self.ops.append(f"{fill[0]:.3f} {fill[1]:.3f} {fill[2]:.3f} rg")
        if stroke is not None:
            self.ops.append(f"{stroke[0]:.3f} {stroke[1]:.3f} {stroke[2]:.3f} RG")
            self.ops.append(f"{lw:.2f} w")
            if dashed:
                self.ops.append("[4 3] 0 d")
        self.ops.append(f"{x:.2f} {y:.2f} {w:.2f} {h:.2f} re")
        if fill is not None and stroke is not None:
            self.ops.append("B")
        elif fill is not None:
            self.ops.append("f")
        elif stroke is not None:
            self.ops.append("S")
        self.ops.append("Q")

    def line(
        self,
        x1: float,
        y1_top: float,
        x2: float,
        y2_top: float,
        color: tuple[float, float, float] = C_RULE,
        lw: float = 0.8,
        dashed: bool = False,
    ) -> None:
        self.ops.append("q")
        self.ops.append(f"{color[0]:.3f} {color[1]:.3f} {color[2]:.3f} RG {lw:.2f} w")
        if dashed:
            self.ops.append("[3 2] 0 d")
        self.ops.append(f"{x1:.2f} {self._y(y1_top):.2f} m {x2:.2f} {self._y(y2_top):.2f} l S")
        self.ops.append("Q")

    def arrow_down(self, x: float, y1_top: float, y2_top: float, color: tuple[float, float, float] = C_STRONG) -> None:
        self.line(x, y1_top, x, y2_top - 3, color=color, lw=1.0)
        y_tip = self._y(y2_top)
        y_base = self._y(y2_top - 5)
        self.ops.append("q")
        self.ops.append(f"{color[0]:.3f} {color[1]:.3f} {color[2]:.3f} rg")
        self.ops.append(f"{x:.2f} {y_tip:.2f} m {x - 3.2:.2f} {y_base:.2f} l {x + 3.2:.2f} {y_base:.2f} l h f")
        self.ops.append("Q")

    def arrow_right(self, x1: float, x2: float, y_top: float, color: tuple[float, float, float] = C_STRONG) -> None:
        self.line(x1, y_top, x2 - 3, y_top, color=color, lw=1.0)
        y = self._y(y_top)
        self.ops.append("q")
        self.ops.append(f"{color[0]:.3f} {color[1]:.3f} {color[2]:.3f} rg")
        self.ops.append(f"{x2:.2f} {y:.2f} m {x2 - 5:.2f} {y + 3:.2f} l {x2 - 5:.2f} {y - 3:.2f} l h f")
        self.ops.append("Q")

    def text(
        self,
        x: float,
        y_top: float,
        s: str,
        font: str = "F1",
        size: float = 10.0,
        color: tuple[float, float, float] = C_INK,
        align: str = "left",
    ) -> None:
        w = est_width(s, font, size)
        tx = x
        if align == "right":
            tx = x - w
        elif align == "center":
            tx = x - w / 2.0
        y = self._y(y_top)
        self.ops.append("q")
        self.ops.append(f"{color[0]:.3f} {color[1]:.3f} {color[2]:.3f} rg")
        self.ops.append(f"BT /{font} {size:.1f} Tf {tx:.2f} {y:.2f} Td ({pdf_escape(s)}) Tj ET")
        self.ops.append("Q")

    def paragraph(
        self,
        x: float,
        y_top: float,
        text: str,
        max_w: float,
        font: str = "F1",
        size: float = 9.0,
        leading: float = 12.2,
        color: tuple[float, float, float] = C_INK,
    ) -> float:
        lines = wrap_text(text, font, size, max_w)
        cy = y_top
        for ln in lines:
            self.text(x, cy, ln, font=font, size=size, color=color)
            cy += leading
        return cy

    def bullets(
        self,
        x: float,
        y_top: float,
        items: list[tuple[str, str]],
        max_w: float,
        size: float = 8.5,
        leading: float = 11.3,
        gap: float = 4.0,
    ) -> float:
        cy = y_top
        for lead, body in items:
            full = f"{lead}: {body}" if lead else body
            lines = wrap_text(full, "F1", size, max_w - 10)
            for idx, ln in enumerate(lines):
                if idx == 0:
                    self.text(x, cy, "-", font="F3", size=size, color=C_MUTED)
                self.text(x + 9, cy, ln, font="F1", size=size, color=C_INK)
                cy += leading
            cy += gap
        return cy

    def add_link(self, x: float, y_top: float, w: float, h: float, target_page_idx: int) -> None:
        y1 = self._y(y_top + h)
        y2 = self._y(y_top)
        self.links.append(LinkAnnot((x, y1, x + w, y2), target_page_idx))


def draw_nav_bar(p: PageCanvas, active_page_idx: int) -> float:
    y = MARGIN_Y
    bx, bw, bh = MARGIN_X, 114, 19
    p.rect(bx, y, bw, bh, fill=C_L1_BG, stroke=C_L1_INK, lw=0.9)
    p.text(bx + 8, y + 12.5, "<- Architecture Map", font="F4", size=7.8, color=C_L1_INK)
    p.add_link(bx, y, bw, bh, 0)

    tab_w = 78
    gap = 4
    total_w = len(NAV_TABS) * tab_w + (len(NAV_TABS) - 1) * gap
    tx = PAGE_W - MARGIN_X - total_w
    for label, target_idx in NAV_TABS:
        is_active = target_idx == active_page_idx
        fill = C_STRONG if is_active else C_PAPER
        fg = C_WHITE if is_active else C_INK
        p.rect(tx, y, tab_w, bh, fill=fill, stroke=C_STRONG if is_active else C_RULE, lw=0.7)
        p.text(tx + tab_w / 2, y + 12.5, label, font="F4" if is_active else "F3", size=7.6, color=fg, align="center")
        p.add_link(tx, y, tab_w, bh, target_idx)
        tx += tab_w + gap

    p.line(MARGIN_X, y + 25, PAGE_W - MARGIN_X, y + 25, color=C_STRONG, lw=1.2)
    return y + 40


def draw_panel(
    p: PageCanvas,
    x: float,
    y: float,
    w: float,
    h: float,
    title: str,
    tag: str = "",
    fill: tuple[float, float, float] = C_WHITE,
    stroke: tuple[float, float, float] = C_RULE,
    accent_left: tuple[float, float, float] | None = None,
    dashed: bool = False,
) -> float:
    p.rect(x, y, w, h, fill=fill, stroke=stroke, lw=1.0 if dashed else 0.8, dashed=dashed)
    if accent_left is not None:
        p.rect(x, y, 3.2, h, fill=accent_left, stroke=None)
    p.text(x + 11, y + 15, title, font="F2", size=10.0, color=C_INK)
    if tag:
        p.text(x + w - 10, y + 14.5, tag, font="F3", size=7.6, color=C_MUTED, align="right")
    p.line(x + 10, y + 21, x + w - 10, y + 21, color=C_RULE, lw=0.6)
    return y + 34


def draw_clickable_card(
    p: PageCanvas,
    x: float,
    y: float,
    w: float,
    h: float,
    title: str,
    page_hint: str,
    desc: str,
    target_idx: int,
    fill: tuple[float, float, float] = C_WHITE,
    stroke: tuple[float, float, float] = C_STRONG,
    dashed: bool = False,
) -> None:
    p.rect(x, y, w, h, fill=fill, stroke=stroke, lw=1.1 if dashed else 0.85, dashed=dashed)
    p.text(x + 9, y + 14, title, font="F2", size=9.0, color=C_INK)
    p.text(x + w - 8, y + 13.5, page_hint, font="F4", size=7.5, color=C_L1_INK, align="right")
    p.paragraph(x + 9, y + 26.5, desc, max_w=w - 18, font="F1", size=7.8, leading=10.1, color=C_MUTED)
    p.add_link(x, y, w, h, target_idx)


def build_page_1_map() -> PageCanvas:
    p = PageCanvas("1. Interactive Architecture Map")
    y = MARGIN_Y

    p.text(MARGIN_X, y + 15, "RUST AI CODING & TRAINING ARCHITECTURE", font="F2", size=16.0, color=C_INK)
    p.text(MARGIN_X, y + 29, "Interactive Reference (rig + graph-flow + Harbor + GEPA + RL) -- Click any box to jump.", font="F1", size=8.8, color=C_MUTED)

    pill_specs = [
        ("Goals & Decisions -> p.2", 1, C_L1_BG, C_L1_INK),
        ("Phase 0-4 Roadmap -> p.8", 7, C_L1_BG, C_L1_INK),
    ]
    px = PAGE_W - MARGIN_X
    for lbl, tidx, bg, fg in reversed(pill_specs):
        pw = est_width(lbl, "F4", 7.6) + 14
        px -= pw
        p.rect(px, y + 4, pw, 18, fill=bg, stroke=fg, lw=0.8)
        p.text(px + 7, y + 15.5, lbl, font="F4", size=7.6, color=fg)
        p.add_link(px, y + 4, pw, 18, tidx)
        px -= 7
    p.text(px, y + 15.5, f"Updated {LAST_UPDATED}", font="F3", size=7.6, color=C_MUTED, align="right")
    p.line(MARGIN_X, y + 36, PAGE_W - MARGIN_X, y + 36, color=C_STRONG, lw=1.4)

    # LAYER 1 BAND
    l1_y, l1_h = y + 45, 128
    p.rect(MARGIN_X, l1_y, CONTENT_W, l1_h, fill=C_L1_BG, stroke=C_L1_INK, lw=0.9)
    p.rect(MARGIN_X, l1_y, 4, l1_h, fill=C_L1_INK)
    p.text(MARGIN_X + 12, l1_y + 15, "LAYER 1  |  RUST AGENT HARNESS -- Bevy ECS Loop, Guardrails & CLI (codebox-rs/)", font="F2", size=9.6, color=C_L1_INK)
    p.text(PAGE_W - MARGIN_X - 10, l1_y + 14.5, "Open Layer 1 -> p.3", font="F4", size=7.6, color=C_L1_INK, align="right")
    p.add_link(PAGE_W - MARGIN_X - 110, l1_y + 3, 105, 16, 2)

    c_y, c_h = l1_y + 24, 94
    w1, w2, w3 = 206, 268, 210
    gap = 10
    x1 = MARGIN_X + 10
    x2 = x1 + w1 + gap
    x3 = x2 + w2 + gap

    draw_clickable_card(
        p, x1, c_y, w1, c_h,
        "Pre-1.0 Rig Adapter Fence", "p.3 ->",
        "rig-harness, rig-ecs, rig-tui, rig-tools, rig-cassette. Isolated in codebox-rig-adapter/ via cargo xtask boundary lint.",
        2, fill=C_WARN_BG, stroke=C_WARN_INK, dashed=True,
    )
    draw_clickable_card(
        p, x2, c_y, w2, c_h,
        "Bevy Loop + TurnPolicy + Headless CLI", "p.3 ->",
        "Enforces Layer 2 TurnProfile via rig-agent TurnPolicy. Deterministic offline rig-cassette YAML replay + MockError::Stalled. Headless codebox-rig -p --json emits RunTrace/ATIF.",
        2, fill=C_WHITE, stroke=C_L1_INK,
    )
    draw_clickable_card(
        p, x3, c_y, w3, c_h,
        "Pure-Rust Guardrails", "p.3 ->",
        "Zero rig deps: GuardVerdict for moved-block (>=5 lines), orphaned-caller, symmetric Tests/ guard, and in-memory TurnDiffTracker (similar).",
        2, fill=C_WHITE, stroke=C_STRONG,
    )

    mid_y1 = l1_y + l1_h
    l23_y = mid_y1 + 26
    left_cx = MARGIN_X + 178
    right_cx = PAGE_W - MARGIN_X - 178
    p.arrow_down(left_cx, mid_y1 + 2, l23_y - 2)
    p.text(left_cx + 8, mid_y1 + 16, "Jev policy + 5-stage workflow", font="F3", size=7.5, color=C_MUTED)
    p.arrow_down(right_cx, mid_y1 + 2, l23_y - 2)
    p.text(right_cx + 8, mid_y1 + 16, "AST / LSP + build & static gates", font="F3", size=7.5, color=C_MUTED)

    # MIDDLE ROW: LAYER 2 -> TurnProfile -> LAYER 3
    gap_23 = 52
    half_w = (CONTENT_W - gap_23) / 2
    l23_h = 178

    p.rect(MARGIN_X, l23_y, half_w, l23_h, fill=C_L2_BG, stroke=C_L2_INK, lw=0.9)
    p.rect(MARGIN_X, l23_y, 4, l23_h, fill=C_L2_INK)
    p.text(MARGIN_X + 12, l23_y + 15, "LAYER 2  |  RUST AGENT RUNTIME (Policy)", font="F2", size=9.4, color=C_L2_INK)
    p.text(MARGIN_X + half_w - 10, l23_y + 14.5, "Open -> p.4", font="F4", size=7.5, color=C_L2_INK, align="right")
    p.add_link(MARGIN_X + half_w - 72, l23_y + 3, 68, 16, 3)

    draw_clickable_card(
        p, MARGIN_X + 10, l23_y + 24, half_w - 20, 68,
        "rig-typesafeai & TurnProfile Ratchet", "p.4 ->",
        "Native TypeSafe Jev emits TurnProfile + monotonic SessionToolRatchet + per-field confidence headroom batch triage. Replaces the Node.js policy-tree runtime.",
        3, fill=C_WHITE, stroke=C_L2_INK,
    )
    draw_clickable_card(
        p, MARGIN_X + 10, l23_y + 100, half_w - 20, 68,
        "graph-flow Workflow & Typed Subagents", "p.4 ->",
        "Read-only Inquiry/Analyst (disk quote verify + BlindPositionLedger) + 5-stage graph-flow (default-features=false, JSON pause).",
        3, fill=C_WHITE, stroke=C_L2_INK,
    )

    l3_x = MARGIN_X + half_w + gap_23
    mid_23_y = l23_y + l23_h / 2
    p.arrow_right(MARGIN_X + half_w + 3, l3_x - 3, mid_23_y, color=C_L2_INK)
    p.text(MARGIN_X + half_w + gap_23 / 2, mid_23_y - 12, "selects", font="F4", size=7.1, color=C_L2_INK, align="center")
    p.text(MARGIN_X + half_w + gap_23 / 2, mid_23_y + 11, "TurnProfile", font="F3", size=6.9, color=C_L2_INK, align="center")

    p.rect(l3_x, l23_y, half_w, l23_h, fill=C_L3_BG, stroke=C_L3_INK, lw=0.9)
    p.rect(l3_x, l23_y, 4, l23_h, fill=C_L3_INK)
    p.text(l3_x + 12, l23_y + 15, "LAYER 3  |  LANGUAGE BACKENDS (codebox-cxx)", font="F2", size=9.4, color=C_L3_INK)
    p.text(l3_x + half_w - 10, l23_y + 14.5, "Open -> p.5", font="F4", size=7.5, color=C_L3_INK, align="right")
    p.add_link(l3_x + half_w - 72, l23_y + 3, 68, 16, 4)

    draw_clickable_card(
        p, l3_x + 10, l23_y + 24, half_w - 20, 62,
        "LanguageBackend Async Trait", "p.5 ->",
        "enclosing_symbol(), scopes_declaring(), verify_build_and_gates(), refactor_tools(). Zero C++ coupling in harness or runtime.",
        4, fill=C_WHITE, stroke=C_L3_INK,
    )

    sub_w = (half_w - 20 - 12) / 3
    sub_y = l23_y + 96
    sub_h = 72
    draw_clickable_card(
        p, l3_x + 10, sub_y, sub_w, sub_h,
        "CodeBox CLI", "p.5 ->",
        "Ph.1: wraps 22 refactor.* CLIs.",
        4, fill=C_WHITE, stroke=C_L3_INK,
    )
    draw_clickable_card(
        p, l3_x + 10 + sub_w + 6, sub_y, sub_w, sub_h,
        "Native C++", "p.5 ->",
        "Ph.3: tree-sitter-cpp + clangd.",
        4, fill=C_WHITE, stroke=C_L3_INK,
    )
    draw_clickable_card(
        p, l3_x + 10 + 2 * (sub_w + 6), sub_y, sub_w, sub_h,
        "Python AST", "p.5 ->",
        "tree-sitter-py, ruff, pytest.",
        4, fill=C_PAPER, stroke=C_RULE,
    )

    # Connectors to Layer 4
    mid_y2 = l23_y + l23_h
    l4_y = mid_y2 + 26
    p.arrow_down(left_cx, mid_y2 + 2, l4_y - 2)
    p.text(left_cx + 8, mid_y2 + 16, "headless CLI -> RunTrace / ATIF", font="F3", size=7.5, color=C_MUTED)
    p.arrow_down(right_cx, mid_y2 + 2, l4_y - 2)
    p.text(right_cx + 8, mid_y2 + 16, "Catch2 + sanitizers + gates", font="F3", size=7.5, color=C_MUTED)

    # LAYER 4 BAND
    l4_h = 114
    p.rect(MARGIN_X, l4_y, CONTENT_W, l4_h, fill=C_L4_BG, stroke=C_L4_INK, lw=0.9)
    p.rect(MARGIN_X, l4_y, 4, l4_h, fill=C_L4_INK)
    p.text(MARGIN_X + 12, l4_y + 15, "LAYER 4  |  EVALUATION, EVOLUTION & RL TRAINING -- Decoupled Over RunTrace / ATIF", font="F2", size=9.6, color=C_L4_INK)
    p.text(PAGE_W - MARGIN_X - 10, l4_y + 14.5, "Harbor p.6 | Train p.7", font="F4", size=7.5, color=C_L4_INK, align="right")
    p.add_link(PAGE_W - MARGIN_X - 125, l4_y + 3, 120, 16, 5)

    e_y, e_h = l4_y + 24, 80
    ew1, ew2, ew3 = 216, 224, 228
    ex1 = MARGIN_X + 10
    ex2 = ex1 + ew1 + 18
    ex3 = ex2 + ew2 + 18
    draw_clickable_card(
        p, ex1, e_y, ew1, e_h,
        "Harbor + Inspect AI", "p.6 ->",
        "Containerized SequenceTree tasks (Evolve | Val | Held-Out), Catch2 + gates, multi-arm standard errors.",
        5, fill=C_WHITE, stroke=C_L4_INK,
    )
    p.arrow_right(ex1 + ew1 + 2, ex2 - 2, e_y + e_h / 2)
    draw_clickable_card(
        p, ex2, e_y, ew2, e_h,
        "GEPA / gepars + RRSI", "p.7 ->",
        "Pareto reflective prompt/policy evolution + bounded analyst/proposer/critic harness code edits.",
        6, fill=C_WHITE, stroke=C_L4_INK,
    )
    p.arrow_right(ex2 + ew2 + 2, ex3 - 2, e_y + e_h / 2)
    draw_clickable_card(
        p, ex3, e_y, ew3, e_h,
        "TRL AsyncGRPO Adapters", "p.7 ->",
        "In-harness RLVR LoRAs via OpenEnv + Harbor -> GGUF for local llama.cpp + optional SWE-Critix.",
        6, fill=C_WHITE, stroke=C_STRONG,
    )

    fy = l4_y + l4_h + 10
    p.rect(MARGIN_X, fy, CONTENT_W, 24, fill=C_PAPER, stroke=C_STRONG, lw=0.8)
    p.text(MARGIN_X + 10, fy + 15, f"Status: {STATUS_LABEL}  |  Rebuild: ./build-pdf.sh", font="F3", size=7.6, color=C_INK)
    p.text(PAGE_W - MARGIN_X - 10, fy + 15, "Open Phase 0-4 Roadmap -> p.8", font="F4", size=7.6, color=C_L1_INK, align="right")
    p.add_link(PAGE_W - MARGIN_X - 165, fy, 165, 24, 7)
    return p


def build_page_2_goals() -> PageCanvas:
    p = PageCanvas("2. Goals, Principles & Decisions Log")
    y = draw_nav_bar(p, 1)
    p.text(MARGIN_X, y + 6, "Goals, Engineering Directives & Red-Teamed Decisions", font="F2", size=14.0, color=C_INK)
    p.text(PAGE_W - MARGIN_X, y + 5, "Source: RustMigration/context.md", font="F3", size=8.0, color=C_MUTED, align="right")

    col_w = (CONTENT_W - 14) / 2
    py = y + 18
    cy = draw_panel(p, MARGIN_X, py, col_w, 212, "Owner Mandate & Zero Sunk-Cost Directives", "Non-Negotiable")
    p.bullets(MARGIN_X + 11, cy, [
        ("Rust-First Harness & Runtime", "Move Layers 1-3 to Rust (rig + graph-flow + rig-typesafeai + phased native tree-sitter-cpp) for compile-time safety, millisecond startup, and rig-cassette offline testing."),
        ("Zero Sunk-Cost Inertia", "Legacy Python/TS plumbing is never a reason to stay on a weaker runtime; even C++ refactoring tools can be cleanly rewritten in native Rust."),
        ("Keep Legacy Intact & Switchable", "Preserve Claude Code + CodeBox hooks + the Pydantic prototype until sealed held-out Harbor benchmarks prove superiority (CODEBOX_ENGINE=legacy|rust|pydantic)."),
        ("Closed-Loop Training Stack", "Separate harness unit tests, verifiable Harbor/Inspect benchmarking, GEPA/RRSI evolution, and RLVR Harness Adapter training."),
    ], col_w - 22, size=8.3, leading=11.0, gap=3.5)

    rx = MARGIN_X + col_w + 14
    cy2 = draw_panel(p, rx, py, col_w, 212, "Maintenance Protocol (Zero Drift)", "Living Spec")
    p.bullets(rx + 11, cy2, [
        ("Four Synced Sources", "Update context.md, rust-integration-analysis.md, evaluation-and-training-plan.md, and visual aids/build-pdf.py together whenever decisions or status change."),
        ("Instant Zero-Dep Rebuild", "Run ./build-pdf.sh (<0.1s, Python 3 stdlib only) to regenerate architecture-docs.pdf with clickable links and outline bookmarks."),
        ("Verify Live Crates First", "rig is pre-1.0 (0.45-0.47+, Rust >=1.97.1). Always verify live Cargo versions and feature flags before editing codebox-rs/."),
        ("Anti-Leakage Rule", "Never inspect or tune against the Sealed Held-Out Harbor task split during GEPA, RRSI, or manual prompt iteration."),
    ], col_w - 22, size=8.3, leading=11.0, gap=3.5)

    ty = py + 224
    th = PAGE_H - MARGIN_Y - ty
    cy3 = draw_panel(p, MARGIN_X, ty, CONTENT_W, th, "Red-Teamed Decisions Log (Verified 2026-12-05)", "Causal Mechanics", fill=C_PAPER)
    rows = [
        ("Fence Pre-1.0 Rig Churn", "Confine rig-harness/rig-ecs/rig-tui/rig-tools to crates/codebox-rig-adapter/ enforced by cargo xtask check-boundaries.", "Prevents pre-1.0 API breaks from cascading into guardrails, runtime, or C++ backend."),
        ("Decouple graph-flow", "Use graph-flow with default-features=false (no postgres, no rig feature) + local JSON/SQLite SessionStorage.", "Avoids rig-core crate version skew and removes Postgres dependency for local CLI runs."),
        ("Phased Native C++", "Phase 1 SubprocessCodeBoxBackend (22 CLIs) -> Phase 3 NativeCxxBackend (tree-sitter-cpp + rayon + async clangd).", "Ships Rust harness immediately while allowing verified 1-for-1 native Rust C++ migration."),
        ("Black-Box RunTrace/ATIF", "Headless codebox-rig -p --json emits RunTrace/ATIF; zero embedded libpython/PyO3 inside Rust binary.", "Keeps single native binary while unlocking Harbor, Inspect AI, GEPA, and TRL RL."),
        ("3-Way Split + RLVR", "Split tasks into Evolve | Val | Sealed Held-Out; use AsyncGRPO RLVR (not plain SFT) for local GGUF LoRAs.", "Eliminates benchmark overfitting and prevents SFT multi-file generalization drops."),
    ]
    c1, c2, c3 = 148, 294, CONTENT_W - 24 - 148 - 294
    ry = cy3 - 4
    p.rect(MARGIN_X + 10, ry - 9, CONTENT_W - 20, 15, fill=C_L1_BG, stroke=C_RULE, lw=0.6)
    p.text(MARGIN_X + 14, ry + 1.5, "DECISION", font="F4", size=7.5, color=C_L1_INK)
    p.text(MARGIN_X + 14 + c1, ry + 1.5, "MECHANISM", font="F4", size=7.5, color=C_L1_INK)
    p.text(MARGIN_X + 14 + c1 + c2, ry + 1.5, "FAILURE MODE PREVENTED", font="F4", size=7.5, color=C_L1_INK)
    ry += 14
    for d, m, w_txt in rows:
        l1 = wrap_text(d, "F2", 7.9, c1 - 8)
        l2 = wrap_text(m, "F1", 7.8, c2 - 10)
        l3 = wrap_text(w_txt, "F1", 7.8, c3 - 8)
        n = max(len(l1), len(l2), len(l3))
        rh = n * 10.0 + 7
        p.line(MARGIN_X + 10, ry + rh - 5, PAGE_W - MARGIN_X - 10, ry + rh - 5, color=C_RULE, lw=0.5)
        for i, ln in enumerate(l1):
            p.text(MARGIN_X + 14, ry + i * 10.0, ln, font="F2", size=7.9, color=C_INK)
        for i, ln in enumerate(l2):
            p.text(MARGIN_X + 14 + c1, ry + i * 10.0, ln, font="F1", size=7.8, color=C_INK)
        for i, ln in enumerate(l3):
            p.text(MARGIN_X + 14 + c1 + c2, ry + i * 10.0, ln, font="F1", size=7.8, color=C_MUTED)
        ry += rh
    return p


def build_page_3_harness() -> PageCanvas:
    p = PageCanvas("3. Layer 1: Rust Agent Harness")
    y = draw_nav_bar(p, 2)
    p.text(MARGIN_X, y + 6, "Layer 1: Rust Agent Harness -- Bevy Loop, Guardrails & Replay Testing", font="F2", size=13.8, color=C_L1_INK)
    p.text(PAGE_W - MARGIN_X, y + 5, "Workspace: codebox-rs/crates/", font="F3", size=8.0, color=C_MUTED, align="right")

    col_w = (CONTENT_W - 14) / 2
    py = y + 18
    cy = draw_panel(p, MARGIN_X, py, col_w, 224, "Pre-1.0 Rig Adapter Fence", "codebox-rig-adapter/", fill=C_WARN_BG, stroke=C_WARN_INK, dashed=True)
    p.bullets(MARGIN_X + 11, cy, [
        ("Isolated Crates", "ONLY workspace crate permitted to depend on rig-harness, rig-ecs, rig-tui, rig-tools, rig-basics, and rig-rmcp (Rust >= 1.97.1)."),
        ("Bevy ECS Modularity", "Agents, turns, and tool calls are Bevy entities; TUI, compaction, approvals, checkpoints, and search are individually toggleable plugins."),
        ("Boundary Lint", "cargo xtask check-boundaries parses cargo metadata in CI and fails if any rig-harness/ecs/tui dependency leaks into runtime, guardrails, or cxx."),
        ("Crash & Secret Safety", "Resumable in-flight tool steps, atomic token refresh, and automatic secret redaction across logs, spill files, and cassettes."),
    ], col_w - 22)

    rx = MARGIN_X + col_w + 14
    cy2 = draw_panel(p, rx, py, col_w, 224, "TurnPolicy, Offline Replay & Headless CLI", "codebox-cli/", fill=C_L1_BG, stroke=C_L1_INK)
    p.bullets(rx + 11, cy2, [
        ("TurnPolicy Enforcement", "Translates Layer 2 TurnProfile into rig-agent TurnPolicy (tool choice, executable tools, output tool) before every turn."),
        ("rig-cassette Replay", "Records real Anthropic/Gemini/Jev/llama.cpp HTTP sessions to YAML and replays them offline in cargo test (<1s, 0 tokens)."),
        ("Fault Injection", "test-utils MockError::Stalled tests mid-turn timeouts, crash recovery, and clean worktree/process cleanup deterministically."),
        ("Headless Trace Mode", "codebox-rig -p '<prompt>' --json --trace-out <path> emits RunTrace/ATIF JSONL + OpenTelemetry GenAI spans for Harbor & GEPA."),
        ("Engine Switcher", "CODEBOX_ENGINE=legacy|rust|pydantic lets you switch cleanly without touching legacy Claude Code hooks."),
    ], col_w - 22)

    ty = py + 236
    th = PAGE_H - MARGIN_Y - ty
    cy3 = draw_panel(p, MARGIN_X, ty, CONTENT_W, th, "Pure-Rust Guardrails (Zero rig Dependencies -> GuardVerdict)", "crates/codebox-guardrails/", accent_left=C_L1_INK)
    p.bullets(MARGIN_X + 11, cy3, [
        ("Moved-Block Check (replaces refactor-gate.sh)", "When an edit adds a new C++ member definition with >=5 consecutive non-trivial existing lines -> GuardVerdict::RetryWithFeedback('Use refactor_encap')."),
        ("Orphaned-Caller Check (replaces refactor-gate.sh decap)", "Before removing a non-virtual definition, queries LanguageBackend caller lookup -> RetryWithFeedback('Use refactor_decap') if callers remain."),
        ("Symmetric Tests/ Delegation Guard (replaces delegate-gate.py)", "Primary agent: blocked on delegate-owned source files, NEVER blocked on Tests/ (writes failing tests first). Delegate agent: ALWAYS blocked on Tests/."),
        ("In-Memory TurnDiffTracker (replaces turn-scope.sh)", "Uses the `similar` diff crate to record pre/post file contents per turn, emitting exact touched/added line maps to static gates with zero /tmp sidecar files."),
    ], CONTENT_W - 22, size=8.5, leading=11.6, gap=5.5)
    return p


def build_page_4_runtime() -> PageCanvas:
    p = PageCanvas("4. Layer 2: Rust Agent Runtime")
    y = draw_nav_bar(p, 3)
    p.text(MARGIN_X, y + 6, "Layer 2: Rust Agent Runtime -- rig-typesafeai, Subagents & graph-flow", font="F2", size=13.8, color=C_L2_INK)
    p.text(PAGE_W - MARGIN_X, y + 5, "crates/codebox-runtime/ | Replaces Node.js policy trees", font="F3", size=8.0, color=C_MUTED, align="right")

    col_w = (CONTENT_W - 14) / 2
    py = y + 18
    cy = draw_panel(p, MARGIN_X, py, col_w, 234, "Native Decision Models & TurnProfile", "runtime/turn_profile.rs", fill=C_L2_BG, stroke=C_L2_INK)
    p.bullets(MARGIN_X + 11, cy, [
        ("Native TypeSafe Jev", "rig-typesafeai executes default_policy, inquiry_route, and batch unit triage directly in Rust -- eliminating the Node.js runtime & MCP IPC."),
        ("TurnProfile + Monotonic Ratchet", "Emits TurnProfile(mode, active_backend, tool_tier, subagent_route, active_guardrails). SessionToolRatchet keeps tool_tier append-only per session so KV prompt caches never bust."),
        ("Calibrated Batch Triage", "Enforces per-field confidence floors + minimum headroom (score[k] - floor[k]) across batch items, with zero silent fallback inside workers."),
        ("Explicit Escalation", "Only uncertain/unfillable interactive routes escalate to frontier models (Claude/Gemini)."),
    ], col_w - 22)

    rx = MARGIN_X + col_w + 14
    cy2 = draw_panel(p, rx, py, col_w, 234, "Typed Read-Only Subagent Runtime", "runtime/subagents.rs", accent_left=C_L2_INK)
    p.bullets(rx + 11, cy2, [
        ("Typed Output + Disk Verification", "InquiryResult & AnalysisResult run verify_claims_on_disk() in-turn, returning exact failing quote diffs while files remain in KV cache."),
        ("Physical Read-Only Toolsets", "Child inquiry/analyst agents receive ReadOnlyFsTools (zero write/edit tools in schema), eliminating post-hoc git status write-guard failures."),
        ("Blind Position Ledger", "BlindPositionLedger validates orchestrator PositionSpec quotes on disk before spawning analyst and withholds position from child prompt."),
        ("Bounded Parallel Fan-Out", "Multi-folder inquiry fans out via tokio::task::JoinSet with bounded concurrency, returning compact typed InquiryResults to parent."),
    ], col_w - 22)

    ty = py + 246
    th = PAGE_H - MARGIN_Y - ty
    cy3 = draw_panel(p, MARGIN_X, ty, CONTENT_W, th, "graph-flow: 5-Stage Outer Workflow & Dependent Multi-Hop Trees", "default-features = false", accent_left=C_L2_INK)

    stages = [
        ("1. Analyze", False),
        ("2. Review", False),
        ("3. 2nd Opinion", False),
        ("4. Propose", False),
        ("WaitForInput", True),
        ("5. Implement", False),
        ("6. Verify", False),
    ]
    sx = MARGIN_X + 12
    sy = cy3 - 2
    for idx, (st, is_pause) in enumerate(stages):
        sw = est_width(st, "F4", 7.6) + 14
        p.rect(sx, sy, sw, 20, fill=C_WARN_BG if is_pause else C_L2_BG, stroke=C_WARN_INK if is_pause else C_L2_INK, lw=0.9, dashed=is_pause)
        p.text(sx + 7, sy + 13, st, font="F4", size=7.6, color=C_WARN_INK if is_pause else C_INK)
        if idx < len(stages) - 1:
            p.arrow_right(sx + sw + 2, sx + sw + 13, sy + 10)
            sx += sw + 15
        else:
            sx += sw

    p.bullets(MARGIN_X + 11, sy + 33, [
        ("Decoupled From rig-core & Postgres", "Enable graph-flow with default-features=false (no postgres, no rig feature). Store only serializable domain WorkflowState in a local JsonFileSessionStorage / SqliteSessionStorage under .codebox/workflows/<run_id>.json."),
        ("Safety & Concurrency Guards", "Uses optimistic-locking SessionConflict checks, with_task_timeout, and with_max_execution_steps; WaitingForInput parks cleanly for human approval before Implement."),
        ("Strict Scope Boundary", "Open-ended repository editing stays inside Layer 1's flexible Bevy Coder loop -- never over-constrained as a rigid static graph."),
    ], CONTENT_W - 22, size=8.4, leading=11.3, gap=4.5)
    return p


def build_page_5_backend() -> PageCanvas:
    p = PageCanvas("5. Layer 3: Pluggable LanguageBackend")
    y = draw_nav_bar(p, 4)
    p.text(MARGIN_X, y + 6, "Layer 3: Pluggable LanguageBackend & Phased Native Rust C++", font="F2", size=13.8, color=C_L3_INK)
    p.text(PAGE_W - MARGIN_X, y + 5, "crates/codebox-cxx/ | Zero C++ Leakage", font="F3", size=8.0, color=C_MUTED, align="right")

    py = y + 18
    cy = draw_panel(p, MARGIN_X, py, CONTENT_W, 190, "LanguageBackend Async Trait (Shared Across All Languages)", "crates/codebox-cxx/src/lib.rs", fill=C_L3_BG, stroke=C_L3_INK)
    p.paragraph(MARGIN_X + 11, cy, "Quote grounding, search-ambiguity detection, and git/container isolation are language-agnostic. All language-specific AST, LSP, and build checks sit behind four async methods:", CONTENT_W - 22, size=8.5, leading=11.2, color=C_INK)

    rows = [
        ("enclosing_symbol(file, line) -> Option<String>", "Returns enclosing function, method, or class for line N.", "verify_claims_on_disk, audit checks"),
        ("scopes_declaring(name) -> Vec<String>", "Lists every class/module/namespace declaring identifier name.", "SearchAmbiguity checks, orphaned-caller guard"),
        ("verify_build_and_gates(wt, lines) -> GateResult", "Compiles worktree, runs tests, and checks design/readability on touched lines.", "Layer 1 settle loop, Harbor verifier"),
        ("refactor_tools() -> Vec<ToolSpec>", "Exposes deterministic AST/LSP refactoring tools for this language.", "Layer 1 Bevy loop (unlocked in Implement)"),
    ]
    ry = cy + 28
    c1, c2, c3 = 238, 244, CONTENT_W - 24 - 238 - 244
    p.rect(MARGIN_X + 10, ry - 9, CONTENT_W - 20, 15, fill=C_WHITE, stroke=C_L3_INK, lw=0.6)
    p.text(MARGIN_X + 14, ry + 1.5, "TRAIT METHOD", font="F4", size=7.5, color=C_L3_INK)
    p.text(MARGIN_X + 14 + c1, ry + 1.5, "RESPONSIBILITY", font="F4", size=7.5, color=C_L3_INK)
    p.text(MARGIN_X + 14 + c1 + c2, ry + 1.5, "CONSUMERS", font="F4", size=7.5, color=C_L3_INK)
    ry += 15
    for sig, resp, cons in rows:
        p.line(MARGIN_X + 10, ry + 21, PAGE_W - MARGIN_X - 10, ry + 21, color=C_RULE, lw=0.5)
        p.text(MARGIN_X + 14, ry + 4, sig, font="F3", size=7.7, color=C_L3_INK)
        p.paragraph(MARGIN_X + 14 + c1, ry + 4, resp, c2 - 10, size=7.8, leading=9.9, color=C_INK)
        p.paragraph(MARGIN_X + 14 + c1 + c2, ry + 4, cons, c3 - 8, size=7.8, leading=9.9, color=C_MUTED)
        ry += 26

    by = py + 202
    bh = PAGE_H - MARGIN_Y - by
    col_w = (CONTENT_W - 14) / 2

    cy2 = draw_panel(p, MARGIN_X, by, col_w, bh, "Phase 1: SubprocessCodeBoxBackend (Fast Path)", "Immediate Delivery", accent_left=C_L3_INK)
    p.bullets(MARGIN_X + 11, cy2, [
        ("Zero Blocking Rewrite", "Wraps the 22 existing CodeBox/refactor/ CLIs and bin/{design-rules,readability}.sh behind LanguageBackend so Phase 1 ships immediately."),
        ("Clean Diff Passing", "Passes in-memory TurnDiffTracker line maps via --touched-lines <file> and CODEBOX_PROJECT_DIR (zero /tmp hook state)."),
        ("Parity Oracle", "Existing CodeBox pytest suites (refactor/tests, bin/tests) serve as the golden regression oracle for Phase 3's native rewrite."),
        ("PythonAstBackend", "Ships alongside in Phase 1 (tree-sitter-python + ruff + pytest) to prove zero C++ assumptions leak into Layers 1, 2, or 4."),
    ], col_w - 22, size=8.4, leading=11.3, gap=4.5)

    rx = MARGIN_X + col_w + 14
    cy3 = draw_panel(p, rx, by, col_w, bh, "Phase 3: NativeCxxBackend", "tree-sitter-cpp + clangd", fill=C_L3_BG, stroke=C_L3_INK)
    p.bullets(rx + 11, cy3, [
        ("Native tree-sitter-cpp + rayon", "Replaces Python/awk scanners (cxx-scan.awk, readability checks, header ordering, moved-block detection) with zero-GIL parallel Rust."),
        ("Warm Async clangd LSP Client", "Maintains a persistent async JSON-RPC clangd session per workspace for millisecond symbol, caller, and rename queries."),
        ("clang-sys Where Needed", "Uses libclang bindings only for exact Clang AST semantic checks (smell, encap, decap, replace) where tree-sitter lacks type resolution."),
        ("Cutover Gate", "Replaces SubprocessCodeBoxBackend only after passing 100% parity against CodeBox's existing test fixtures."),
    ], col_w - 22, size=8.4, leading=11.3, gap=4.5)
    return p


def build_page_6_harbor() -> PageCanvas:
    p = PageCanvas("6. Layer 4A: Harbor & Inspect AI Benchmarking")
    y = draw_nav_bar(p, 5)
    p.text(MARGIN_X, y + 6, "Layer 4A: Verifiable Benchmarking -- Harbor + Inspect AI Over RunTrace", font="F2", size=13.8, color=C_L4_INK)
    p.text(PAGE_W - MARGIN_X, y + 5, "eval-train/ | Black-Box CLI + ATIF Contract", font="F3", size=8.0, color=C_MUTED, align="right")

    col_w = (CONTENT_W - 14) / 2
    py = y + 18
    cy = draw_panel(p, MARGIN_X, py, col_w, 228, "Harbor Containerized SequenceTree Tasks", "eval-train/harbor_tasks/", fill=C_L4_BG, stroke=C_L4_INK)
    p.bullets(MARGIN_X + 11, cy, [
        ("Deterministic Sandbox", "Each task bundles task.toml, instruction.md, slim CMake/Ninja/LLVM/Catch2 Dockerfile, solution/solve.sh, and tests/test.sh."),
        ("Verified Before Entry", "Every task must pass `harbor tasks test <task> --solution` before entering any split (zero broken verifiers)."),
        ("Anti-Tampering Verifier", "tests/test.sh verifies checksums of protected Tests/ & -fsanitize=realtime flags, compiles, runs Catch2, checks touched-line design/readability gates, and verifies disk quotes."),
        ("Local + Cloud Scaling", "Runs locally via Docker (1-4 concurrent) or bursts to Daytona / Modal (--n-concurrent 32-100) for large sweeps."),
    ], col_w - 22)

    rx = MARGIN_X + col_w + 14
    cy2 = draw_panel(p, rx, py, col_w, 228, "Inspect AI Statistical Grading & Multi-Arm Parity", "RunTrace / ATIF", accent_left=C_L4_INK)
    p.bullets(rx + 11, cy2, [
        ("True Cross-Arm Neutrality", "codebox-rig -p --json, claude-code, pi, and pydantic-codebox-harness all run inside identical Harbor containers and emit normalized ATIF / RunTrace JSONL."),
        ("Statistical Rigor", "Run >=3 repeats per task and compute standard errors with Inspect AI before promoting any prompt, guardrail, or harness change."),
        ("Zero-Token Re-Grading", "Saved RunTrace/ATIF archives allow re-scoring updated evaluators or grounding checks offline without paying LLM tokens again."),
        ("Replaces treeval/ Bloat", "Retires ~160 KB of bespoke CodeBox/treeval/ runner/scoring plumbing while keeping git/container isolation and quote/search checks."),
    ], col_w - 22)

    ty = py + 240
    th = PAGE_H - MARGIN_Y - ty
    cy3 = draw_panel(p, MARGIN_X, ty, CONTENT_W, th, "Strict 3-Way Anti-Leakage Data Split (Non-Negotiable)", "Prevents Benchmark Overfitting", fill=C_WARN_BG, stroke=C_WARN_INK, dashed=True)
    w3 = (CONTENT_W - 24 - 20) / 3
    bx1 = MARGIN_X + 12
    bx2 = bx1 + w3 + 10
    bx3 = bx2 + w3 + 10
    bh = th - 42

    c_a = draw_panel(p, bx1, cy3 - 4, w3, bh, "1. Evolve Split (40-50%)", "6-8 Tasks", fill=C_WHITE, stroke=C_RULE)
    p.bullets(bx1 + 10, c_a - 2, [
        ("", "Used for minibatch rollouts and failure-trace reflection in GEPA and RRSI."),
        ("", "Full compiler/test/quote logs fed as Actionable Side Information."),
    ], w3 - 20, size=8.1, leading=10.8, gap=4.0)

    c_b = draw_panel(p, bx2, cy3 - 4, w3, bh, "2. Val / Pareto Split (25-30%)", "3-5 Tasks", fill=C_WHITE, stroke=C_RULE)
    p.bullets(bx2 + 10, c_b - 2, [
        ("", "Used strictly for GEPA Pareto selection and RRSI candidate acceptance."),
        ("", "Candidates must beat baseline by >1.5x standard error."),
    ], w3 - 20, size=8.1, leading=10.8, gap=4.0)

    c_c = draw_panel(p, bx3, cy3 - 4, w3, bh, "3. Sealed Held-Out (25-30%)", "3-5 Tasks", fill=C_WHITE, stroke=C_WARN_INK)
    p.bullets(bx3 + 10, c_c - 2, [
        ("", "NEVER read by GEPA, RRSI proposers, or manual prompt authors."),
        ("", "Evaluated only at formal Phase 2/3/4 promotion gates; refreshed periodically."),
    ], w3 - 20, size=8.1, leading=10.8, gap=4.0)
    return p


def build_page_7_training() -> PageCanvas:
    p = PageCanvas("7. Layer 4B: GEPA, RRSI & RL Harness Adapters")
    y = draw_nav_bar(p, 6)
    p.text(MARGIN_X, y + 6, "Layer 4B: Closed-Loop Harness Evolution & In-Harness RL Training", font="F2", size=13.8, color=C_L4_INK)
    p.text(PAGE_W - MARGIN_X, y + 5, "Source: RustMigration/evaluation-and-training-plan.md", font="F3", size=8.0, color=C_MUTED, align="right")

    col_w = (CONTENT_W - 14) / 2
    py = y + 18
    cy = draw_panel(p, MARGIN_X, py, col_w, 232, "Loop 3A: GEPA / gepars (Prompts & Policy)", "eval-train/gepa_optimize.py", fill=C_L4_BG, stroke=C_L4_INK)
    p.bullets(MARGIN_X + 11, cy, [
        ("What It Evolves", "TurnProfile classifier instructions, inquiry/analyst prompts, tool descriptions, and GuardVerdict retry phrasing."),
        ("Actionable Side Info", "Harbor tests/test.sh logs exact compiler errors, failing Catch2 lines, and bad quote diffs into oa.log() for reflective mutation."),
        ("Multi-Objective Pareto", "Optimizes (pass@1, grounding, design_gate, token_efficiency) jointly so prompts never pass by burning 3x tokens."),
        ("Strict Budgets", "Capped max_metric_calls (60-150), Evolve+Val only; Rust Epistates/gepars available for native JSON-serializable runs."),
    ], col_w - 22)

    rx = MARGIN_X + col_w + 14
    cy2 = draw_panel(p, rx, py, col_w, 232, "Loop 3B: Meta-Harness / RRSI (Harness Code)", "eval-train/rrsi_loop.py", accent_left=C_L4_INK)
    p.bullets(rx + 11, cy2, [
        ("Analyst -> Proposer -> Critic", "Mirrors CodeBox's own review discipline, pointed at codebox-rs/ crates using failed Evolve RunTraces."),
        ("Hard Regularizers", "Strict max files/LOC per iteration; forbids task-specific branching or weakening verifiers/boundary lints."),
        ("3-Stage Acceptance", "(1) cargo test + rig-cassette + boundary lint green, (2) Val Harbor gain > noise floor, (3) human/critic review."),
        ("Order of Operations", "Always stabilize Loop 3 (harness + prompts) BEFORE running Loop 4 RL weight training."),
    ], col_w - 22)

    ty = py + 244
    th = PAGE_H - MARGIN_Y - ty
    cy3 = draw_panel(p, MARGIN_X, ty, CONTENT_W, th, "Loop 4: In-Harness RL Harness Adapters (TRL AsyncGRPO + OpenEnv + Harbor -> GGUF)", "For Local llama.cpp Models", fill=C_PAPER, stroke=C_STRONG)
    p.bullets(MARGIN_X + 11, cy3, [
        ("Why RLVR Beats Plain SFT (HPO, arXiv:2610.22791)", "Plain SFT overfits to teacher imitation and drops multi-file resolve rates. Training a LoRA via asynchronous GRPO *inside* live codebox-rig teaches the model our exact tools and guardrails while cutting token usage."),
        ("Anti-Reward-Hacking Verifiable Reward", "Primary +1.0 ONLY when anti-tamper checksum + compile + Catch2 + -fsanitize=realtime pass. Secondary shaping (+0.15 static gates, +0.10 quote grounding, bounded efficiency) unlocks ONLY when primary == 1.0."),
        ("Hardware & Export Path", "Run AsyncGRPOTrainer + OpenEnv + Harbor on cloud GPU burst (HF Jobs / Modal + Daytona sandboxes) for 27B-30B models; export merged/LoRA weights to GGUF for local 12GB/36GB llama.cpp inference."),
        ("Optional SWE-Critix Trajectory Verifier", "Only after deterministic verifiers saturate, post-train a compact verifier (small annotated SFT + outcome RL) evaluated explicitly on failed-trajectory recall."),
    ], CONTENT_W - 22, size=8.4, leading=11.4, gap=4.8)
    return p


def build_page_8_roadmap() -> PageCanvas:
    p = PageCanvas("8. Phase 0-4 Implementation Roadmap")
    y = draw_nav_bar(p, 7)
    p.text(MARGIN_X, y + 6, "Phased Implementation Roadmap & Legacy Cutover Gates", font="F2", size=14.0, color=C_INK)
    p.text(PAGE_W - MARGIN_X, y + 5, "Target Repo: SequenceTree | Legacy Intact Until Phase 4", font="F3", size=8.0, color=C_MUTED, align="right")

    col_w = (CONTENT_W - 14) / 2
    py = y + 18
    cy = draw_panel(p, MARGIN_X, py, col_w, 242, "Phase 1 -- Vertical Spike (codebox-rs + Harbor Smoke)", "Next Step", fill=C_L1_BG, stroke=C_L1_INK)
    p.bullets(MARGIN_X + 11, cy, [
        ("1. Minimal CodeBox Hygiene", "Add --touched-lines and CODEBOX_PROJECT_DIR to CodeBox/lib/gates.sh & bin/{design-rules,readability}.sh (zero breaking changes)."),
        ("2. Scaffold codebox-rs/", "Implement codebox-guardrails, codebox-runtime (rig-typesafeai + graph-flow local JSON), codebox-cxx (SubprocessCodeBoxBackend + PythonAstBackend), codebox-rig-adapter, codebox-cli, and xtask boundary lint."),
        ("3. Deterministic Cassette Gate", "Commit rig-cassette YAML fixtures + MockError::Stalled + guardrail + pause/resume tests passing in cargo test."),
        ("4. Harbor Smoke Gate", "Author 3 SequenceTree Harbor tasks (harbor tasks test --solution passing) + verify codebox-rig -p --json RunTrace/ATIF output."),
    ], col_w - 22, size=8.3, leading=11.0, gap=4.0)

    rx = MARGIN_X + col_w + 14
    cy2 = draw_panel(p, rx, py, col_w, 242, "Phase 2 -- Multi-Arm Benchmark & GEPA/RRSI", "Promotion Gate", fill=C_L4_BG, stroke=C_L4_INK)
    p.bullets(rx + 11, cy2, [
        ("Locked 12-18 Task Suite", "Partition SequenceTree Harbor tasks into Evolve (6-8), Val/Pareto (3-5), and Sealed Held-Out (3-5)."),
        ("Multi-Arm Baseline", "Run >=3 repeats with Inspect AI standard errors across Claude Code (legacy), Pi/Pydantic reference, and codebox-rig."),
        ("Closed-Loop Evolution", "Run GEPA on TurnProfile + inquiry/analyst prompts and bounded RRSI on harness middleware (Evolve + Val only)."),
        ("Sealed Held-Out Gate", "Verify codebox-rig matches or beats Claude Code on Catch2 + -fsanitize=realtime + static gates + >=95% grounding."),
    ], col_w - 22, size=8.3, leading=11.0, gap=4.0)

    ty = py + 254
    th = PAGE_H - MARGIN_Y - ty
    cy3 = draw_panel(p, MARGIN_X, ty, CONTENT_W, th, "Phase 3 (Native C++ + RL Adapters) & Phase 4 (Legacy Debt Retirement)", "Execute Only After Sealed Gate", fill=C_PAPER, stroke=C_STRONG)
    w2 = (CONTENT_W - 24 - 12) / 2
    bx1 = MARGIN_X + 12
    bx2 = bx1 + w2 + 12
    bh = th - 42

    c_a = draw_panel(p, bx1, cy3 - 4, w2, bh, "Phase 3: Native Rust C++ & Harness Adapters", "Optimization", fill=C_WHITE, stroke=C_L3_INK)
    p.bullets(bx1 + 10, c_a - 2, [
        ("NativeCxxBackend", "Port hot-path AST/LSP/gate operations to tree-sitter-cpp + rayon + async clangd + clang-sys with 100% CodeBox pytest parity."),
        ("RL Harness Adapter LoRA", "Run TRL AsyncGRPOTrainer + OpenEnv + Harbor on cloud GPU burst; export GGUF LoRA for local llama.cpp and verify on sealed held-out split."),
    ], w2 - 20, size=8.2, leading=10.8, gap=4.0)

    c_b = draw_panel(p, bx2, cy3 - 4, w2, bh, "Phase 4: Legacy Retirement Checklist", "Clean Cutover", fill=C_WHITE, stroke=C_WARN_INK)
    p.bullets(bx2 + 10, c_b - 2, [
        ("Retire Hooks & Node.js Runtime", "Delete CodeBox/hooks/hooks.json, delegate-gate.py, refactor-gate.sh, turn-scope.sh, the Node.js flow runtime, and MCP configs (keep Electron canvas offline only)."),
        ("Retire Legacy treeval/", "Delete ~160 KB of CodeBox/treeval/ once all regression suites run in Harbor + Inspect AI."),
    ], w2 - 20, size=8.2, leading=10.8, gap=4.0)
    return p


def write_pdf(pages: list[PageCanvas], output_path: Path) -> None:
    objs: dict[int, bytes] = {}
    next_id = 8

    page_ids: list[int] = []
    content_ids: list[int] = []
    outline_ids: list[int] = []
    annot_ids_per_page: list[list[int]] = []

    for p in pages:
        pid = next_id
        cid = next_id + 1
        oid = next_id + 2
        next_id += 3
        page_ids.append(pid)
        content_ids.append(cid)
        outline_ids.append(oid)
        aids: list[int] = []
        for _ in p.links:
            aids.append(next_id)
            next_id += 1
        annot_ids_per_page.append(aids)

    objs[3] = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"
    objs[4] = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold >>"
    objs[5] = b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>"
    objs[6] = b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier-Bold >>"

    objs[1] = b"<< /Type /Catalog /Pages 2 0 R /Outlines 7 0 R /PageMode /UseOutlines >>"
    kids = " ".join(f"{pid} 0 R" for pid in page_ids)
    objs[2] = f"<< /Type /Pages /Kids [{kids}] /Count {len(pages)} >>".encode()
    objs[7] = f"<< /Type /Outlines /First {outline_ids[0]} 0 R /Last {outline_ids[-1]} 0 R /Count {len(pages)} >>".encode()

    for idx, p in enumerate(pages):
        pid = page_ids[idx]
        cid = content_ids[idx]
        oid = outline_ids[idx]
        aids = annot_ids_per_page[idx]

        stream = ("\n".join(p.ops) + "\n").encode("latin-1")
        objs[cid] = f"<< /Length {len(stream)} >>\nstream\n".encode() + stream + b"endstream"

        annots_entry = f" /Annots [{' '.join(f'{a} 0 R' for a in aids)}]" if aids else ""
        objs[pid] = (
            f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {PAGE_W:.0f} {PAGE_H:.0f}] "
            f"/Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R /F4 6 0 R >> >> "
            f"/Contents {cid} 0 R{annots_entry} >>"
        ).encode()

        prev_ref = f" /Prev {outline_ids[idx - 1]} 0 R" if idx > 0 else ""
        next_ref = f" /Next {outline_ids[idx + 1]} 0 R" if idx < len(pages) - 1 else ""
        objs[oid] = (
            f"<< /Title ({pdf_escape(p.title)}) /Parent 7 0 R{prev_ref}{next_ref} "
            f"/Dest [{pid} 0 R /Fit] >>"
        ).encode()

        for link, aid in zip(p.links, aids):
            x1, y1, x2, y2 = link.rect
            target_pid = page_ids[link.target_page_idx]
            objs[aid] = (
                f"<< /Type /Annot /Subtype /Link /Rect [{x1:.2f} {y1:.2f} {x2:.2f} {y2:.2f}] "
                f"/Border [0 0 0] /Dest [{target_pid} 0 R /Fit] >>"
            ).encode()

    buf = bytearray(b"%PDF-1.4\n%\xe2\xe3\xcf\xd3\n")
    offsets: dict[int, int] = {}
    max_id = max(objs.keys())
    for obj_id in range(1, max_id + 1):
        offsets[obj_id] = len(buf)
        buf.extend(f"{obj_id} 0 obj\n".encode())
        buf.extend(objs[obj_id])
        buf.extend(b"\nendobj\n")

    xref_pos = len(buf)
    buf.extend(f"xref\n0 {max_id + 1}\n0000000000 65535 f \n".encode())
    for obj_id in range(1, max_id + 1):
        buf.extend(f"{offsets[obj_id]:010d} 00000 n \n".encode())

    buf.extend(
        f"trailer\n<< /Size {max_id + 1} /Root 1 0 R >>\nstartxref\n{xref_pos}\n%%EOF\n".encode()
    )
    output_path.write_bytes(buf)


def main() -> None:
    out_dir = Path(__file__).resolve().parent
    pdf_path = out_dir / "architecture-docs.pdf"
    pages = [
        build_page_1_map(),
        build_page_2_goals(),
        build_page_3_harness(),
        build_page_4_runtime(),
        build_page_5_backend(),
        build_page_6_harbor(),
        build_page_7_training(),
        build_page_8_roadmap(),
    ]
    write_pdf(pages, pdf_path)
    total_links = sum(len(p.links) for p in pages)
    print(f"Built {pdf_path} ({pdf_path.stat().st_size} bytes, {len(pages)} pages, {total_links} clickable links)")


if __name__ == "__main__":
    main()
