//! Caret placement, pointer hit-testing, selection highlight geometry,
//! grapheme/word/line movement (`unicode-segmentation`), bidi utilities
//! (`unicode-bidi`), and IME preedit composition helpers.

use crate::layout::{LayoutLine, PositionedGlyph, TextLayout};
use anakot_core::VectorTextDirection;
use std::ops::Range;
use unicode_bidi::{BidiInfo, Level};
use unicode_segmentation::UnicodeSegmentation;

/// Side affinity when a byte offset falls on a line-wrap or bidi boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Affinity {
    /// Attached to the preceding character/line visually.
    Upstream,
    /// Attached to the following character/line visually.
    #[default]
    Downstream,
}

/// Logical caret/hit-test position within the original text buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TextPosition {
    pub byte_offset: usize,
    pub affinity: Affinity,
}

impl TextPosition {
    pub const fn new(byte_offset: usize, affinity: Affinity) -> Self {
        Self {
            byte_offset,
            affinity,
        }
    }
}

/// Caret rectangle in node-local y-down coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CaretRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub line_index: usize,
    pub is_rtl: bool,
}

/// Highlight rectangle for a selected text range in node-local y-down coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SelectionRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub line_index: usize,
}

/// Byte range in the composed display string representing an active IME preedit.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PreeditRange {
    pub range: Range<usize>,
    /// Optional caret byte offset relative to `range.start`.
    pub cursor_offset: Option<usize>,
}

impl PreeditRange {
    pub fn clamped(&self, text: &str) -> Self {
        let start = clamp_char_boundary(text, self.range.start);
        let end = clamp_char_boundary(text, self.range.end.max(start));
        let len = end - start;
        let cursor_offset = self
            .cursor_offset
            .map(|off| clamp_char_boundary(&text[start..end], off.min(len)));
        Self {
            range: start..end,
            cursor_offset,
        }
    }
}

/// Non-destructive IME composition state spliced into displayed text during shaping.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImePreedit {
    pub text: String,
    pub cursor_offset: Option<usize>,
}

impl ImePreedit {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Splices `self.text` over `replace_range` inside `base_text` and returns the
    /// combined string plus the [`PreeditRange`] covering the active composition.
    pub fn compose(&self, base_text: &str, replace_range: Range<usize>) -> (String, Option<PreeditRange>) {
        let start = clamp_char_boundary(base_text, replace_range.start);
        let end = clamp_char_boundary(base_text, replace_range.end.max(start));
        if self.text.is_empty() {
            return (base_text.to_string(), None);
        }
        let mut composed = String::with_capacity(base_text.len() - (end - start) + self.text.len());
        composed.push_str(&base_text[..start]);
        let pre_start = composed.len();
        composed.push_str(&self.text);
        let pre_end = composed.len();
        composed.push_str(&base_text[end..]);
        let cursor_offset = self
            .cursor_offset
            .map(|c| clamp_char_boundary(&self.text, c.min(self.text.len())));
        (
            composed,
            Some(PreeditRange {
                range: pre_start..pre_end,
                cursor_offset,
            }),
        )
    }
}

/// Standard text editing cursor motions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EditKeyMotion {
    Left,
    Right,
    WordLeft,
    WordRight,
    LineStart,
    LineEnd,
    Up,
    Down,
    DocStart,
    DocEnd,
}

/// Clamps `byte_offset` down to the nearest valid UTF-8 character boundary within `text`.
pub fn clamp_char_boundary(text: &str, byte_offset: usize) -> usize {
    let mut idx = byte_offset.min(text.len());
    while idx > 0 && !text.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

/// Moves backward by one extended grapheme cluster (preserving Thai combining marks & emoji ZWJ).
pub fn prev_grapheme(text: &str, byte_offset: usize) -> usize {
    let offset = clamp_char_boundary(text, byte_offset);
    if offset == 0 {
        return 0;
    }
    let mut last = 0usize;
    for (idx, _) in text[..offset].grapheme_indices(true) {
        last = idx;
    }
    last
}

/// Moves forward by one extended grapheme cluster.
pub fn next_grapheme(text: &str, byte_offset: usize) -> usize {
    let offset = clamp_char_boundary(text, byte_offset);
    if offset >= text.len() {
        return text.len();
    }
    let mut iter = text[offset..].graphemes(true);
    match iter.next() {
        Some(g) => offset + g.len(),
        None => text.len(),
    }
}

/// Moves backward to the start of the previous Unicode word boundary.
pub fn prev_word(text: &str, byte_offset: usize) -> usize {
    let offset = clamp_char_boundary(text, byte_offset);
    if offset == 0 {
        return 0;
    }
    let mut target = 0usize;
    for (idx, word) in text.unicode_word_indices() {
        if idx < offset {
            target = idx;
        } else {
            let _ = word;
            break;
        }
    }
    target
}

/// Moves forward to the end of the next Unicode word boundary.
pub fn next_word(text: &str, byte_offset: usize) -> usize {
    let offset = clamp_char_boundary(text, byte_offset);
    if offset >= text.len() {
        return text.len();
    }
    for (idx, word) in text.unicode_word_indices() {
        let end = idx + word.len();
        if end > offset {
            return end;
        }
    }
    text.len()
}

/// Returns the byte range of the word containing `byte_offset` (for double-click selection).
pub fn word_range_at(text: &str, byte_offset: usize) -> Range<usize> {
    let offset = clamp_char_boundary(text, byte_offset);
    for (idx, word) in text.unicode_word_indices() {
        let end = idx + word.len();
        if offset >= idx && offset < end {
            return idx..end;
        }
    }
    if offset < text.len() {
        let next = next_grapheme(text, offset);
        return offset..next;
    }
    if offset > 0 {
        let prev = prev_grapheme(text, offset);
        return prev..offset;
    }
    0..0
}

/// Returns the byte range of the visual line containing `byte_offset` (for triple-click).
pub fn line_range_at(layout: &TextLayout, text: &str, byte_offset: usize) -> Range<usize> {
    let offset = clamp_char_boundary(text, byte_offset);
    if layout.lines.is_empty() {
        return 0..0;
    }
    let idx = find_line_index(layout, TextPosition::new(offset, Affinity::Downstream));
    let line = &layout.lines[idx];
    clamp_char_boundary(text, line.byte_start)..clamp_char_boundary(text, line.byte_end)
}

/// Returns the byte offset of the visual line start.
pub fn line_start(layout: &TextLayout, text: &str, pos: TextPosition) -> TextPosition {
    if layout.lines.is_empty() {
        return TextPosition::new(0, Affinity::Downstream);
    }
    let idx = find_line_index(layout, pos);
    TextPosition::new(
        clamp_char_boundary(text, layout.lines[idx].byte_start),
        Affinity::Downstream,
    )
}

/// Returns the byte offset of the visual line end (before any `\n`).
pub fn line_end(layout: &TextLayout, text: &str, pos: TextPosition) -> TextPosition {
    if layout.lines.is_empty() {
        return TextPosition::new(0, Affinity::Upstream);
    }
    let idx = find_line_index(layout, pos);
    TextPosition::new(
        clamp_char_boundary(text, layout.lines[idx].byte_end),
        Affinity::Upstream,
    )
}

/// Computes per-character Unicode Bidi levels for `text`.
pub fn bidi_levels(text: &str) -> Vec<Level> {
    if text.is_empty() {
        return Vec::new();
    }
    let info = BidiInfo::new(text, None);
    info.levels
}

/// Returns `true` when the resolved Unicode Bidi level at `byte_offset` is odd (RTL).
pub fn is_rtl_at(text: &str, byte_offset: usize) -> bool {
    if text.is_empty() {
        return false;
    }
    let offset = clamp_char_boundary(text, byte_offset);
    let info = BidiInfo::new(text, None);
    if offset < info.levels.len() {
        info.levels[offset].is_rtl()
    } else {
        info.levels.last().is_some_and(Level::is_rtl)
    }
}

/// Computes the caret rectangle in node-local y-down coordinates for `pos`.
pub fn caret_rect(layout: &TextLayout, text: &str, pos: TextPosition) -> CaretRect {
    let offset = clamp_char_boundary(text, pos.byte_offset);
    if layout.lines.is_empty() {
        return CaretRect {
            x: 0.0,
            y: 0.0,
            width: if layout.direction == VectorTextDirection::Vertical {
                layout.width.max(12.0)
            } else {
                1.5
            },
            height: if layout.direction == VectorTextDirection::Vertical {
                1.5
            } else {
                layout.height.max(16.0)
            },
            line_index: 0,
            is_rtl: false,
        };
    }

    let line_idx = find_line_index(layout, TextPosition::new(offset, pos.affinity));
    let line = &layout.lines[line_idx];

    if layout.direction == VectorTextDirection::Vertical {
        return caret_rect_vertical(line, offset, pos.affinity);
    }

    let mut chosen: Option<(f64, bool)> = None;
    let is_line_rtl = is_rtl_at(text, line.byte_start);

    // First look for an exact glyph cluster edge match matching affinity.
    for glyph in &line.glyphs {
        if offset == glyph.byte_start && pos.affinity == Affinity::Downstream {
            chosen = Some((leading_edge_x(glyph), glyph.is_rtl));
            break;
        }
        if offset == glyph.byte_end && pos.affinity == Affinity::Upstream {
            chosen = Some((trailing_edge_x(glyph), glyph.is_rtl));
            break;
        }
    }

    // Next check cluster interiors (e.g., inside ligatures/multi-char clusters) via interpolation.
    if chosen.is_none() {
        for glyph in &line.glyphs {
            if offset > glyph.byte_start && offset < glyph.byte_end {
                let span = (glyph.byte_end - glyph.byte_start).max(1) as f64;
                let frac = (offset - glyph.byte_start) as f64 / span;
                let x = if glyph.is_rtl {
                    glyph.x + glyph.advance * (1.0 - frac)
                } else {
                    glyph.x + glyph.advance * frac
                };
                chosen = Some((x, glyph.is_rtl));
                break;
            }
        }
    }

    // Fall back to opposite-affinity edge match.
    if chosen.is_none() {
        for glyph in &line.glyphs {
            if offset == glyph.byte_start {
                chosen = Some((leading_edge_x(glyph), glyph.is_rtl));
                break;
            }
            if offset == glyph.byte_end {
                chosen = Some((trailing_edge_x(glyph), glyph.is_rtl));
                break;
            }
        }
    }

    let (x, is_rtl) = chosen.unwrap_or_else(|| {
        if let Some(first) = line.glyphs.first() {
            if let Some(last) = line.glyphs.last() {
                if offset <= line.byte_start {
                    if is_line_rtl {
                        (last.x + last.advance, true)
                    } else {
                        (first.x, false)
                    }
                } else if is_line_rtl {
                    (first.x, true)
                } else {
                    (last.x + last.advance, false)
                }
            } else {
                (line.x, is_line_rtl)
            }
        } else {
            (line.x, is_line_rtl)
        }
    });

    CaretRect {
        x,
        y: line.y,
        width: 1.5,
        height: line.height.max(1.0),
        line_index: line_idx,
        is_rtl,
    }
}

/// Hit-tests a node-local `(x, y)` coordinate and returns the nearest character boundary + affinity.
pub fn hit_test(layout: &TextLayout, text: &str, x: f64, y: f64) -> TextPosition {
    if layout.lines.is_empty() || text.is_empty() {
        return TextPosition::new(0, Affinity::Downstream);
    }

    if layout.direction == VectorTextDirection::Vertical {
        return hit_test_vertical(layout, text, x, y);
    }

    // Pick closest line vertically.
    let line_idx = if y <= layout.lines[0].y {
        0
    } else if let Some(last) = layout.lines.last() {
        if y >= last.y + last.height {
            layout.lines.len() - 1
        } else {
            layout
                .lines
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    let da = dist_to_interval(y, a.y, a.y + a.height);
                    let db = dist_to_interval(y, b.y, b.y + b.height);
                    da.total_cmp(&db)
                })
                .map(|(i, _)| i)
                .unwrap_or(0)
        }
    } else {
        0
    };

    let line = &layout.lines[line_idx];
    if line.glyphs.is_empty() {
        return TextPosition::new(clamp_char_boundary(text, line.byte_start), Affinity::Downstream);
    }

    // Check glyph hitboxes left-to-right visually.
    for glyph in &line.glyphs {
        let g_left = glyph.x;
        let g_right = glyph.x + glyph.advance;
        if x >= g_left && x <= g_right {
            let mid = (g_left + g_right) * 0.5;
            let raw = if glyph.is_rtl {
                if x < mid {
                    TextPosition::new(glyph.byte_end, Affinity::Upstream)
                } else {
                    TextPosition::new(glyph.byte_start, Affinity::Downstream)
                }
            } else if x < mid {
                TextPosition::new(glyph.byte_start, Affinity::Downstream)
            } else {
                TextPosition::new(glyph.byte_end, Affinity::Upstream)
            };
            return TextPosition::new(clamp_char_boundary(text, raw.byte_offset), raw.affinity);
        }
    }

    // Outside visual glyph span: pick nearest visual edge.
    let left_glyph = line
        .glyphs
        .iter()
        .min_by(|a, b| a.x.total_cmp(&b.x))
        .expect("non-empty glyphs");
    let right_glyph = line
        .glyphs
        .iter()
        .max_by(|a, b| (a.x + a.advance).total_cmp(&(b.x + b.advance)))
        .expect("non-empty glyphs");

    if x <= left_glyph.x {
        let raw = if left_glyph.is_rtl {
            TextPosition::new(left_glyph.byte_end, Affinity::Upstream)
        } else {
            TextPosition::new(left_glyph.byte_start, Affinity::Downstream)
        };
        return TextPosition::new(clamp_char_boundary(text, raw.byte_offset), raw.affinity);
    }
    if x >= right_glyph.x + right_glyph.advance {
        let raw = if right_glyph.is_rtl {
            TextPosition::new(right_glyph.byte_start, Affinity::Downstream)
        } else {
            TextPosition::new(right_glyph.byte_end, Affinity::Upstream)
        };
        return TextPosition::new(clamp_char_boundary(text, raw.byte_offset), raw.affinity);
    }

    // Between two glyphs (e.g. expanded tracking): choose nearest boundary.
    let nearest = line
        .glyphs
        .iter()
        .min_by(|a, b| {
            let da = dist_to_interval(x, a.x, a.x + a.advance);
            let db = dist_to_interval(x, b.x, b.x + b.advance);
            da.total_cmp(&db)
        })
        .expect("non-empty glyphs");
    let mid = nearest.x + nearest.advance * 0.5;
    let raw = if nearest.is_rtl {
        if x < mid {
            TextPosition::new(nearest.byte_end, Affinity::Upstream)
        } else {
            TextPosition::new(nearest.byte_start, Affinity::Downstream)
        }
    } else if x < mid {
        TextPosition::new(nearest.byte_start, Affinity::Downstream)
    } else {
        TextPosition::new(nearest.byte_end, Affinity::Upstream)
    };
    TextPosition::new(clamp_char_boundary(text, raw.byte_offset), raw.affinity)
}

/// Computes merged highlight rectangles covering `start..end` (order-independent).
pub fn selection_rects(
    layout: &TextLayout,
    text: &str,
    start: usize,
    end: usize,
) -> Vec<SelectionRect> {
    let a = clamp_char_boundary(text, start.min(end));
    let b = clamp_char_boundary(text, start.max(end));
    if a == b || layout.lines.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    for line in &layout.lines {
        if line.byte_end < a || line.byte_start >= b {
            // Check empty line fully inside selection.
            if !(line.byte_start >= a && line.byte_start < b && line.byte_start == line.byte_end) {
                continue;
            }
        }

        if layout.direction == VectorTextDirection::Vertical {
            let mut intervals: Vec<(f64, f64)> = Vec::new();
            for glyph in &line.glyphs {
                if let Some((y0, y1)) = vertical_glyph_slice(glyph, a, b) {
                    intervals.push((y0, y1));
                }
            }
            if intervals.is_empty() && line.byte_start >= a && line.byte_start < b {
                let h = (line.width.max(12.0) * 0.35).max(6.0);
                out.push(SelectionRect {
                    x: line.x,
                    y: line.y,
                    width: line.width.max(1.0),
                    height: h,
                    line_index: line.index,
                });
                continue;
            }
            merge_intervals(&mut intervals);
            for (y0, y1) in intervals {
                if y1 > y0 {
                    out.push(SelectionRect {
                        x: line.x,
                        y: y0,
                        width: line.width.max(1.0),
                        height: y1 - y0,
                        line_index: line.index,
                    });
                }
            }
            continue;
        }

        let mut intervals: Vec<(f64, f64)> = Vec::new();
        for glyph in &line.glyphs {
            if let Some((x0, x1)) = horizontal_glyph_slice(glyph, a, b) {
                intervals.push((x0, x1));
            }
        }

        if intervals.is_empty() {
            if line.byte_start >= a && line.byte_start < b {
                out.push(SelectionRect {
                    x: line.x,
                    y: line.y,
                    width: 6.0,
                    height: line.height.max(1.0),
                    line_index: line.index,
                });
            }
            continue;
        }

        merge_intervals(&mut intervals);
        for (x0, x1) in intervals {
            if x1 > x0 {
                out.push(SelectionRect {
                    x: x0,
                    y: line.y,
                    width: x1 - x0,
                    height: line.height.max(1.0),
                    line_index: line.index,
                });
            }
        }
    }

    out
}

/// Applies a keyboard editing motion and returns the new caret position plus
/// updated preferred cross-axis coordinate (retained across consecutive Up/Down moves).
pub fn move_caret(
    layout: &TextLayout,
    text: &str,
    pos: TextPosition,
    motion: EditKeyMotion,
    preferred_cross: Option<f64>,
) -> (TextPosition, Option<f64>) {
    let offset = clamp_char_boundary(text, pos.byte_offset);
    let cur = TextPosition::new(offset, pos.affinity);
    match motion {
        EditKeyMotion::Left => (
            TextPosition::new(prev_grapheme(text, offset), Affinity::Downstream),
            None,
        ),
        EditKeyMotion::Right => (
            TextPosition::new(next_grapheme(text, offset), Affinity::Upstream),
            None,
        ),
        EditKeyMotion::WordLeft => (
            TextPosition::new(prev_word(text, offset), Affinity::Downstream),
            None,
        ),
        EditKeyMotion::WordRight => (
            TextPosition::new(next_word(text, offset), Affinity::Upstream),
            None,
        ),
        EditKeyMotion::LineStart => (line_start(layout, text, cur), None),
        EditKeyMotion::LineEnd => (line_end(layout, text, cur), None),
        EditKeyMotion::DocStart => (TextPosition::new(0, Affinity::Downstream), None),
        EditKeyMotion::DocEnd => (TextPosition::new(text.len(), Affinity::Upstream), None),
        EditKeyMotion::Up => move_vertical(layout, text, cur, -1, preferred_cross),
        EditKeyMotion::Down => move_vertical(layout, text, cur, 1, preferred_cross),
    }
}

/// Moves vertically by `delta_lines` visual lines while retaining `preferred_x`.
pub fn move_vertical(
    layout: &TextLayout,
    text: &str,
    pos: TextPosition,
    delta_lines: isize,
    preferred_cross: Option<f64>,
) -> (TextPosition, Option<f64>) {
    if layout.lines.is_empty() {
        return (TextPosition::new(0, Affinity::Downstream), None);
    }
    let line_idx = find_line_index(layout, pos);
    let rect = caret_rect(layout, text, pos);
    let target_idx = (line_idx as isize + delta_lines)
        .clamp(0, (layout.lines.len() - 1) as isize) as usize;
    if target_idx == line_idx {
        let edge = if delta_lines < 0 {
            line_start(layout, text, pos)
        } else {
            line_end(layout, text, pos)
        };
        return (edge, preferred_cross);
    }

    let target = &layout.lines[target_idx];
    if layout.direction == VectorTextDirection::Vertical {
        let keep_y = preferred_cross.unwrap_or(rect.y);
        let hit = hit_test(layout, text, target.x + target.width * 0.5, keep_y);
        (hit, Some(keep_y))
    } else {
        let keep_x = preferred_cross.unwrap_or(rect.x);
        let hit = hit_test(layout, text, keep_x, target.y + target.height * 0.5);
        (hit, Some(keep_x))
    }
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

fn leading_edge_x(glyph: &PositionedGlyph) -> f64 {
    if glyph.is_rtl {
        glyph.x + glyph.advance
    } else {
        glyph.x
    }
}

fn trailing_edge_x(glyph: &PositionedGlyph) -> f64 {
    if glyph.is_rtl {
        glyph.x
    } else {
        glyph.x + glyph.advance
    }
}

fn dist_to_interval(val: f64, lo: f64, hi: f64) -> f64 {
    if val < lo {
        lo - val
    } else if val > hi {
        val - hi
    } else {
        0.0
    }
}

fn find_line_index(layout: &TextLayout, pos: TextPosition) -> usize {
    let offset = pos.byte_offset;
    let mut best = 0usize;
    for (idx, line) in layout.lines.iter().enumerate() {
        if offset >= line.byte_start && offset <= line.byte_end {
            // At a soft-wrap boundary shared by consecutive lines, affinity selects which line.
            if offset == line.byte_end
                && pos.affinity == Affinity::Downstream
                && idx + 1 < layout.lines.len()
                && layout.lines[idx + 1].byte_start == offset
            {
                return idx + 1;
            }
            return idx;
        }
        if offset > line.byte_end {
            best = idx;
        }
    }
    best
}

fn caret_rect_vertical(line: &LayoutLine, offset: usize, affinity: Affinity) -> CaretRect {
    let mut y = line.y;
    for glyph in &line.glyphs {
        let g_top = glyph.y - glyph.font_size * 0.85;
        let g_bot = g_top + glyph.font_size.max(1.0);
        if offset == glyph.byte_start && affinity == Affinity::Downstream {
            y = g_top;
            break;
        }
        if offset == glyph.byte_end && affinity == Affinity::Upstream {
            y = g_bot;
            break;
        }
        if offset >= glyph.byte_start && offset < glyph.byte_end {
            y = g_top;
            break;
        }
        y = g_bot;
    }
    CaretRect {
        x: line.x,
        y,
        width: line.width.max(1.0),
        height: 1.5,
        line_index: line.index,
        is_rtl: false,
    }
}

fn hit_test_vertical(layout: &TextLayout, text: &str, x: f64, y: f64) -> TextPosition {
    let col_idx = layout
        .lines
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let da = dist_to_interval(x, a.x, a.x + a.width);
            let db = dist_to_interval(x, b.x, b.x + b.width);
            da.total_cmp(&db)
        })
        .map(|(i, _)| i)
        .unwrap_or(0);
    let col = &layout.lines[col_idx];
    if col.glyphs.is_empty() {
        return TextPosition::new(clamp_char_boundary(text, col.byte_start), Affinity::Downstream);
    }
    for glyph in &col.glyphs {
        let top = glyph.y - glyph.font_size * 0.85;
        let bot = top + glyph.font_size.max(1.0);
        if y <= bot {
            let mid = (top + bot) * 0.5;
            let raw = if y < mid {
                TextPosition::new(glyph.byte_start, Affinity::Downstream)
            } else {
                TextPosition::new(glyph.byte_end, Affinity::Upstream)
            };
            return TextPosition::new(clamp_char_boundary(text, raw.byte_offset), raw.affinity);
        }
    }
    let last = col.glyphs.last().expect("non-empty col glyphs");
    TextPosition::new(clamp_char_boundary(text, last.byte_end), Affinity::Upstream)
}

fn horizontal_glyph_slice(glyph: &PositionedGlyph, sel_start: usize, sel_end: usize) -> Option<(f64, f64)> {
    let gs = glyph.byte_start;
    let ge = glyph.byte_end;
    if ge <= gs || ge <= sel_start || gs >= sel_end {
        return None;
    }
    let ov_s = gs.max(sel_start);
    let ov_e = ge.min(sel_end);
    if ov_s >= ov_e {
        return None;
    }
    let span = (ge - gs) as f64;
    let f0 = (ov_s - gs) as f64 / span;
    let f1 = (ov_e - gs) as f64 / span;
    if glyph.is_rtl {
        let x0 = glyph.x + glyph.advance * (1.0 - f1);
        let x1 = glyph.x + glyph.advance * (1.0 - f0);
        Some((x0, x1))
    } else {
        let x0 = glyph.x + glyph.advance * f0;
        let x1 = glyph.x + glyph.advance * f1;
        Some((x0, x1))
    }
}

fn vertical_glyph_slice(glyph: &PositionedGlyph, sel_start: usize, sel_end: usize) -> Option<(f64, f64)> {
    if glyph.byte_end <= sel_start || glyph.byte_start >= sel_end {
        return None;
    }
    let top = glyph.y - glyph.font_size * 0.85;
    let bot = top + glyph.font_size.max(1.0);
    Some((top, bot))
}

fn merge_intervals(intervals: &mut Vec<(f64, f64)>) {
    if intervals.len() <= 1 {
        return;
    }
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut write = 0usize;
    for read in 1..intervals.len() {
        let (s, e) = intervals[read];
        if s <= intervals[write].1 + 0.5 {
            intervals[write].1 = intervals[write].1.max(e);
        } else {
            write += 1;
            intervals[write] = (s, e);
        }
    }
    intervals.truncate(write + 1);
}
