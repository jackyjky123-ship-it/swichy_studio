//! Comprehensive Phase 5 test corpus for `anakot-text`.

use anakot_core::{
    ParagraphStyle, RunStyle, SceneTextMeasure, StyleRun, TextAutoResize, TextCase,
    TextDecoration, TextFontStyle, TextHorizontalAlign, TextListStyle, TextVerticalAlign,
    TextWrapStyle, VectorTextData, VectorTextDirection,
};
use anakot_text::{
    bidi_levels, caret_rect, clamp_char_boundary, classify_char_script, hit_test, is_rtl_at,
    line_range_at, move_caret, next_grapheme, next_word, prev_grapheme, prev_word,
    scripts_in_text, selection_rects, word_range_at, Affinity, EditKeyMotion, FontCatalog,
    FontScript, GlyphDecorationKind, ImePreedit, LayoutRequest, PreeditRange, ShapingBackend,
    TextEngine, TextLayout, TextPosition,
};
use anakot_vector::{Color, Paint};
use cosmic_text::FontSystem;
use std::sync::{Arc, OnceLock};
use std::time::Instant;

fn shared_engine() -> &'static TextEngine {
    static ENGINE: OnceLock<TextEngine> = OnceLock::new();
    ENGINE.get_or_init(TextEngine::new)
}

fn make_text(characters: &str, font_size: f64) -> VectorTextData {
    let mut data = VectorTextData {
        characters: characters.to_string(),
        ..VectorTextData::default()
    };
    data.base_style.font_size = font_size;
    data.base_style.line_height = 1.25;
    data
}

#[test]
fn font_catalog_discovers_families_and_deterministic_fallback_chain() {
    let engine = shared_engine();
    let families = engine.available_font_families();
    assert!(!families.is_empty(), "system fonts should be discovered");

    let summaries = engine.font_family_summaries();
    assert_eq!(families.len(), summaries.len());
    for s in &summaries {
        assert!(!s.weights.is_empty());
        assert!(!s.styles.is_empty());
    }

    let chain = engine.fallback_chain();
    assert!(!chain.latin.is_empty(), "expected Latin fallback font");

    let ordered = chain.ordered_all();
    assert!(!ordered.is_empty());

    // Script classification order: Latin -> Thai -> CJK -> Arabic -> Hebrew -> Symbol -> Emoji.
    assert_eq!(classify_char_script('A'), FontScript::Latin);
    assert_eq!(classify_char_script('ก'), FontScript::Thai);
    assert_eq!(classify_char_script('漢'), FontScript::Cjk);
    assert_eq!(classify_char_script('ع'), FontScript::Arabic);
    assert_eq!(classify_char_script('ש'), FontScript::Hebrew);
    assert_eq!(classify_char_script('→'), FontScript::Symbol);
    assert_eq!(classify_char_script('😀'), FontScript::Emoji);

    let scripts = scripts_in_text("😀 → שלום مرحبا 漢 ก A");
    assert_eq!(
        scripts,
        vec![
            FontScript::Latin,
            FontScript::Thai,
            FontScript::Cjk,
            FontScript::Arabic,
            FontScript::Hebrew,
            FontScript::Symbol,
            FontScript::Emoji,
        ]
    );

    let chain = engine.fallback_chain();
    assert!(engine.fallback_font_for_char('A', None).is_some());
    if !chain.thai.is_empty() {
        assert!(engine.fallback_font_for_char('ก', None).is_some());
    }
    if !chain.cjk.is_empty() {
        assert!(engine.fallback_font_for_char('漢', None).is_some());
    }
    if !chain.emoji.is_empty() {
        assert!(engine.fallback_font_for_char('😀', None).is_some());
    }

    // Verify FontCatalog defers fvar probing until requested and resets on refresh.
    let fs = FontSystem::new();
    let mut cat = FontCatalog::from_font_system(&fs);
    assert!(!cat.variable_flags_populated());
    cat.populate_variable_axis_flags(&fs);
    assert!(cat.variable_flags_populated());
    cat.refresh(&fs);
    assert!(!cat.variable_flags_populated());

    // If any installed font has variable axes, inspecting it via skrifa succeeds cleanly.
    if let Some(var_fam) = summaries.iter().find(|s| s.has_variable_axes) {
        let axes = engine.variable_axes_for_family(&var_fam.family);
        assert!(!axes.is_empty());
        for axis in axes {
            assert_eq!(axis.tag.len(), 4);
            assert!(axis.min_value <= axis.max_value);
        }
    }
}

#[test]
fn rich_spans_overlapping_runs_decorations_and_case_transforms() {
    let engine = shared_engine();
    let mut data = make_text("Hello world styled", 24.0);
    data.runs.push(StyleRun {
        start: 0,
        end: 11,
        style: RunStyle {
            font_size: 28.0,
            font_weight: 700,
            decoration: TextDecoration::Underline,
            fills: vec![Paint::solid(Color::from_rgba_f32(1.0, 0.2, 0.2, 1.0))],
            ..RunStyle::default()
        },
    });
    // Later overlapping run overrides earlier run on bytes 6..11.
    data.runs.push(StyleRun {
        start: 6,
        end: 11,
        style: RunStyle {
            font_size: 36.0,
            font_style: TextFontStyle::Italic,
            decoration: TextDecoration::Strikethrough,
            text_case: TextCase::Upper,
            fills: vec![Paint::solid(Color::from_rgba_f32(0.1, 0.8, 0.2, 1.0))],
            ..RunStyle::default()
        },
    });
    // Small caps run.
    data.runs.push(StyleRun {
        start: 12,
        end: 18,
        style: RunStyle {
            font_size: 24.0,
            text_case: TextCase::SmallCaps,
            ..RunStyle::default()
        },
    });

    let layout = engine.layout_uncached(&data, None, None, None);
    assert_eq!(layout.line_count(), 1);
    assert!(layout.glyph_count() >= 16);

    // Verify overlapping run index 1 won for bytes inside "world".
    let world_glyph = layout.lines[0]
        .glyphs
        .iter()
        .find(|g| g.byte_start >= 6 && g.byte_start < 11)
        .expect("world glyph should exist");
    assert_eq!(world_glyph.run_style_index, Some(1));
    assert!(world_glyph.font_size > 34.0);

    // SmallCaps shrinks lowercase letters compared to base font size.
    let small_glyph = layout.lines[0]
        .glyphs
        .iter()
        .find(|g| g.byte_start == 12)
        .expect("small caps glyph should exist");
    assert!(small_glyph.font_size < 22.0);

    assert!(layout
        .decorations
        .iter()
        .any(|d| d.kind == GlyphDecorationKind::Underline));
    assert!(layout
        .decorations
        .iter()
        .any(|d| d.kind == GlyphDecorationKind::Strikethrough));

    // Tracking widens line advance.
    let mut tracked = make_text("TRACKING", 24.0);
    let w0 = engine.layout_uncached(&tracked, None, None, None).width;
    tracked.base_style.tracking = 8.0;
    let w1 = engine.layout_uncached(&tracked, None, None, None).width;
    assert!(w1 > w0 + 40.0, "expected tracking to widen line: {w0} vs {w1}");
}

#[test]
fn auto_resize_wrap_balance_max_lines_and_ellipsis() {
    let engine = shared_engine();
    let sample = "Designing crisp vector typography requires balanced line breaking and clean truncation rules across widths.";

    // WidthAndHeight expands to fit single line without constraint.
    let mut auto = make_text(sample, 20.0);
    auto.auto_resize = TextAutoResize::WidthAndHeight;
    let single = engine.layout_uncached(&auto, None, None, None);
    assert_eq!(single.line_count(), 1);
    assert!(single.width > 500.0);

    // Height auto-resize wraps at max_width and reports box width == max_width.
    auto.auto_resize = TextAutoResize::Height;
    let normal_wrap = engine.layout_uncached(&auto, Some(300.0), None, None);
    assert!(normal_wrap.line_count() >= 3);
    assert!((normal_wrap.width - 300.0).abs() < 1e-6);

    // Balance wrap produces <= normal line count with tighter/equal max line width.
    auto.paragraph.wrap_style = TextWrapStyle::Balance;
    let balanced = engine.layout_uncached(&auto, Some(300.0), None, None);
    assert_eq!(balanced.line_count(), normal_wrap.line_count());
    let normal_max = normal_wrap
        .lines
        .iter()
        .map(|l| l.width)
        .fold(0.0_f64, f64::max);
    let balanced_max = balanced
        .lines
        .iter()
        .map(|l| l.width)
        .fold(0.0_f64, f64::max);
    assert!(balanced_max <= normal_max + 1.0);

    // max_lines + ellipsis truncates cleanly.
    auto.paragraph = ParagraphStyle {
        max_lines: Some(2),
        ellipsis: true,
        ..ParagraphStyle::default()
    };
    let trunc = engine.layout_uncached(&auto, Some(300.0), None, None);
    assert_eq!(trunc.line_count(), 2);
    assert!(trunc.truncated);
    assert!(trunc.lines[1].is_truncated);
    assert!(trunc.lines[1].width <= 301.0);

    // AutoResize::None clamps to explicit max_height.
    let mut fixed = make_text("Line 1\nLine 2\nLine 3\nLine 4", 20.0);
    fixed.auto_resize = TextAutoResize::None;
    fixed.paragraph.ellipsis = true;
    let fixed_layout = engine.layout_uncached(&fixed, Some(300.0), Some(56.0), None);
    assert!((fixed_layout.height - 56.0).abs() < 1e-6);
    assert!(fixed_layout.line_count() <= 2);
    assert!(fixed_layout.truncated);

    // SceneTextMeasure matches layout dimensions.
    let measured = engine.measure_text(&auto, Some(300.0), None);
    let expected = engine.layout(&auto, Some(300.0), None).measure_result();
    assert_eq!(measured, expected);
}

#[test]
fn lists_indent_spacing_justify_and_vertical_flow() {
    let engine = shared_engine();
    let mut list_doc = make_text("Alpha\nBeta\nGamma", 20.0);
    list_doc.paragraph.list_style = TextListStyle::Numbered;
    list_doc.paragraph.indent = 16.0;
    list_doc.paragraph.spacing = 12.0;
    let list_layout = engine.layout_uncached(&list_doc, Some(400.0), None, None);
    assert_eq!(list_layout.line_count(), 3);
    assert_eq!(
        list_layout.lines[0].list_prefix.as_ref().map(|p| p.text.as_str()),
        Some("1. ")
    );
    assert_eq!(
        list_layout.lines[2].list_prefix.as_ref().map(|p| p.text.as_str()),
        Some("3. ")
    );
    assert!(list_layout.lines[0].x > 16.0);
    let dy = list_layout.lines[1].y - (list_layout.lines[0].y + list_layout.lines[0].height);
    assert!((dy - 12.0).abs() < 0.1, "expected paragraph spacing 12, got {dy}");

    // Justified stretches non-final wrapped lines to box width.
    let mut justified = make_text(
        "one two three four five six seven eight nine ten eleven twelve",
        20.0,
    );
    justified.auto_resize = TextAutoResize::Height;
    justified.paragraph.align = TextHorizontalAlign::Justified;
    let jl = engine.layout_uncached(&justified, Some(220.0), None, None);
    assert!(jl.line_count() >= 2);
    assert!((jl.lines[0].width - 220.0).abs() < 2.0);

    // Vertical flow creates parallel stacked columns.
    let mut vert = make_text("ABC\nDE", 24.0);
    vert.paragraph.direction = VectorTextDirection::Vertical;
    vert.paragraph.align = TextHorizontalAlign::Right;
    vert.paragraph.valign = TextVerticalAlign::Middle;
    let vl = engine.layout_uncached(&vert, None, None, None);
    assert_eq!(vl.direction, VectorTextDirection::Vertical);
    assert_eq!(vl.line_count(), 2);
    // Right-aligned vertical columns place column 0 to the right of column 1.
    assert!(vl.lines[0].x > vl.lines[1].x);
    assert!(vl.lines[1].y > 0.0, "middle valign should center shorter column");

    // Vertical caret and hit-test work cleanly.
    let vc = caret_rect(&vl, &vert.characters, TextPosition::new(0, Affinity::Downstream));
    assert!(vc.width > vc.height, "vertical caret should be horizontal bar");
    let vh = hit_test(&vl, &vert.characters, vl.lines[0].x + 5.0, vl.lines[0].y + 2.0);
    assert_eq!(vh.byte_offset, 0);
}

#[test]
fn caret_hit_test_selection_and_editing_keys() {
    let engine = shared_engine();
    let text = "Hello world\nHi\nThird line here";
    let data = make_text(text, 24.0);
    let layout = engine.layout_uncached(&data, None, None, None);
    assert_eq!(layout.line_count(), 3);

    // Caret rect advances monotonically on LTR line 0.
    let mut prev_x = -1.0;
    for i in 0..=11 {
        let c = caret_rect(&layout, text, TextPosition::new(i, Affinity::Downstream));
        assert!(c.x >= prev_x, "caret x went backward at byte {i}: {} < {}", c.x, prev_x);
        prev_x = c.x;

        // Round-trip hit-test near caret mid-height.
        let hit = hit_test(&layout, text, c.x + 0.2, c.y + c.height * 0.5);
        assert!(
            hit.byte_offset.abs_diff(i) <= 1,
            "hit_test at byte {i} returned {}",
            hit.byte_offset
        );
    }

    // Multi-line selection (including reversed range order).
    let sel_fwd = selection_rects(&layout, text, 6, 20);
    let sel_rev = selection_rects(&layout, text, 20, 6);
    assert_eq!(sel_fwd, sel_rev);
    assert_eq!(sel_fwd.len(), 3);

    // Double-click word range & triple-click line range.
    assert_eq!(word_range_at(text, 7), 6..11);
    assert_eq!(line_range_at(&layout, text, 13), 12..14);

    // Editing-key navigation + preferred X retention across short line "Hi".
    let end_line0 = caret_rect(&layout, text, TextPosition::new(11, Affinity::Upstream));
    let (down1, keep_x) = move_caret(
        &layout,
        text,
        TextPosition::new(11, Affinity::Upstream),
        EditKeyMotion::Down,
        None,
    );
    assert_eq!(down1.byte_offset, 14); // Clamped to end of "Hi".
    assert!(keep_x.is_some());
    assert!((keep_x.unwrap() - end_line0.x).abs() < 1e-6);

    let (down2, _) = move_caret(&layout, text, down1, EditKeyMotion::Down, keep_x);
    let landed = caret_rect(&layout, text, down2);
    assert_eq!(landed.line_index, 2);
    assert!((landed.x - end_line0.x).abs() < 20.0, "expected retained preferred X near end of line 0");

    let (w_left, _) = move_caret(
        &layout,
        text,
        TextPosition::new(11, Affinity::Upstream),
        EditKeyMotion::WordLeft,
        None,
    );
    assert_eq!(w_left.byte_offset, 6);
    let (w_right, _) = move_caret(&layout, text, w_left, EditKeyMotion::WordRight, None);
    assert_eq!(w_right.byte_offset, 11);

    let (ls, _) = move_caret(&layout, text, TextPosition::new(8, Affinity::Downstream), EditKeyMotion::LineStart, None);
    assert_eq!(ls.byte_offset, 0);
    let (le, _) = move_caret(&layout, text, ls, EditKeyMotion::LineEnd, None);
    assert_eq!(le.byte_offset, 11);
    let (ds, _) = move_caret(&layout, text, le, EditKeyMotion::DocStart, None);
    assert_eq!(ds.byte_offset, 0);
    let (de, _) = move_caret(&layout, text, ds, EditKeyMotion::DocEnd, None);
    assert_eq!(de.byte_offset, text.len());

    // Mid-UTF-8 byte offset clamping never panics.
    let thai = "สวัสดี";
    assert_eq!(clamp_char_boundary(thai, 1), 0);
    let _ = caret_rect(&layout, thai, TextPosition::new(1, Affinity::Downstream));
}

#[test]
fn bidi_arabic_hebrew_thai_cjk_emoji_and_ime_preedit() {
    let engine = shared_engine();

    // Bidi mixed English + Arabic.
    let bidi_text = "Hello مرحبا World";
    let levels = bidi_levels(bidi_text);
    assert_eq!(levels.len(), bidi_text.len());
    let arabic_start = bidi_text.find('م').unwrap();
    assert!(is_rtl_at(bidi_text, arabic_start));
    assert!(!is_rtl_at(bidi_text, 0));

    let bidi_data = make_text(bidi_text, 28.0);
    let bidi_layout = engine.layout_uncached(&bidi_data, None, None, None);
    assert!(bidi_layout.lines[0].glyphs.iter().any(|g| g.is_rtl));
    let rtl_caret = caret_rect(
        &bidi_layout,
        bidi_text,
        TextPosition::new(arabic_start, Affinity::Downstream),
    );
    assert!(rtl_caret.is_rtl);
    let rtl_sel = selection_rects(&bidi_layout, bidi_text, arabic_start, arabic_start + 6);
    assert!(!rtl_sel.is_empty());

    // Thai combining vowel & tone mark stay inside single grapheme step.
    let thai_text = "สวัสดีครับ ภาษาไทย";
    let thai_data = make_text(thai_text, 28.0);
    let thai_layout = engine.layout_uncached(&thai_data, None, None, None);
    assert!(thai_layout.glyph_count() > 0);
    let g1 = next_grapheme(thai_text, 0);
    let g2 = next_grapheme(thai_text, g1);
    assert!(g2 > g1 + 3, "Thai base + combining mark should step together");
    assert_eq!(prev_grapheme(thai_text, g2), g1);
    let thai_prev = prev_word(thai_text, thai_text.len());
    assert!(thai_prev < thai_text.len() && thai_text.is_char_boundary(thai_prev));
    let thai_next = next_word(thai_text, 0);
    assert!(thai_next > 0 && thai_text.is_char_boundary(thai_next));

    // CJK wrapping & hit-test (when CJK script fonts are installed).
    if !engine.fallback_chain().cjk.is_empty() {
        let cjk_text = "こんにちは世界 你好世界 안녕하세요";
        let cjk_data = make_text(cjk_text, 24.0);
        let cjk_layout = engine.layout_uncached(&cjk_data, Some(220.0), None, None);
        assert!(cjk_layout.line_count() >= 2);
        assert!(cjk_layout.glyph_count() >= 10);
    }

    // Emoji grapheme + ZWJ preservation + color-emoji strike fallback.
    let zwj = "👨‍👩‍👧‍👦";
    assert_eq!(next_grapheme(zwj, 0), zwj.len());
    assert_eq!(prev_grapheme(zwj, zwj.len()), 0);

    let emoji_text = "Hi 😀🎉!";
    let emoji_data = make_text(emoji_text, 32.0);
    let emoji_outlines = engine.extract_outlines(&emoji_data, None, None);
    assert!(
        !emoji_outlines.glyphs.is_empty(),
        "ASCII glyphs should extract vector outlines"
    );
    let has_color_font = engine
        .fallback_chain()
        .emoji
        .iter()
        .any(|f| f.to_ascii_lowercase().contains("color"));
    if has_color_font {
        assert!(
            !emoji_outlines.color_emojis.is_empty(),
            "expected color-emoji PNG strike fallback for 😀🎉"
        );
        let strike = &emoji_outlines.color_emojis[0];
        assert!(strike.width > 0 && strike.height > 0);
        assert!(strike.rgba.len() >= (strike.width * strike.height * 4) as usize);
    }

    // IME preedit composition emits PreeditUnderline decoration without mutating base text.
    let ime = ImePreedit {
        text: "にほんご".to_string(),
        cursor_offset: Some(6),
    };
    let (composed, pre_range) = ime.compose("Type: .", 6..6);
    assert_eq!(composed, "Type: にほんご.");
    let pre = pre_range.expect("preedit range");
    let pre_data = make_text(&composed, 24.0);
    let pre_layout = engine.layout_uncached(&pre_data, None, None, Some(pre));
    assert!(pre_layout
        .decorations
        .iter()
        .any(|d| d.kind == GlyphDecorationKind::PreeditUnderline));
}

#[test]
fn outlines_extract_skrifa_bezpaths_for_latin_thai_and_cjk() {
    let engine = shared_engine();
    let sample = "Anakot ไทย 漢字";
    let mut data = make_text(sample, 40.0);
    data.runs.push(StyleRun {
        start: 0,
        end: 6,
        style: RunStyle {
            font_size: 40.0,
            decoration: TextDecoration::Underline,
            ..RunStyle::default()
        },
    });
    let extracted = engine.extract_outlines(&data, None, None);
    let has_thai_and_cjk =
        !engine.fallback_chain().thai.is_empty() && !engine.fallback_chain().cjk.is_empty();
    let min_glyphs = if has_thai_and_cjk { 10 } else { 6 };
    assert!(
        extracted.glyphs.len() >= min_glyphs,
        "expected >= {min_glyphs} outlined glyphs, got {}",
        extracted.glyphs.len()
    );
    assert!(!extracted.decorations.is_empty());

    let combined = extracted.combined_path();
    assert!(!combined.elements().is_empty());
    for el in combined.elements() {
        let ok = match *el {
            anakot_vector::PathEl::MoveTo(p) | anakot_vector::PathEl::LineTo(p) => {
                p.x.is_finite() && p.y.is_finite()
            }
            anakot_vector::PathEl::QuadTo(a, b) => {
                a.x.is_finite() && a.y.is_finite() && b.x.is_finite() && b.y.is_finite()
            }
            anakot_vector::PathEl::CurveTo(a, b, c) => {
                a.x.is_finite()
                    && a.y.is_finite()
                    && b.x.is_finite()
                    && b.y.is_finite()
                    && c.x.is_finite()
                    && c.y.is_finite()
            }
            anakot_vector::PathEl::ClosePath => true,
        };
        assert!(ok, "outline contained non-finite point");
    }
}

#[test]
fn lru_cache_stats_eviction_and_custom_shaping_backend() {
    let engine = TextEngine::with_cache_capacity(4);
    let data = make_text("Cached line", 22.0);
    let a = engine.layout(&data, Some(200.0), None);
    let b = engine.layout(&data, Some(200.0), None);
    assert!(Arc::ptr_eq(&a, &b));
    let stats = engine.cache_stats();
    assert_eq!(stats.hits, 1);
    assert_eq!(stats.misses, 1);

    // Fill beyond capacity (4) to verify eviction keeps cache bounded.
    for i in 0..8 {
        let d = make_text(&format!("Item {i}"), 20.0);
        let _ = engine.layout(&d, None, None);
    }
    assert!(engine.cache_stats().entries <= 4);

    // Preedit creates distinct cache entry.
    let p_a = engine.layout_with_preedit(
        &data,
        Some(200.0),
        None,
        Some(PreeditRange {
            range: 0..6,
            cursor_offset: None,
        }),
    );
    assert!(!Arc::ptr_eq(&a, &p_a));

    engine.clear_cache();
    assert_eq!(engine.cache_stats().entries, 0);

    // Custom swappable ShapingBackend proof.
    struct DummyBackend;
    impl ShapingBackend for DummyBackend {
        fn shape_and_layout(
            &mut self,
            _font_system: &mut FontSystem,
            catalog: &FontCatalog,
            request: &LayoutRequest<'_>,
        ) -> TextLayout {
            TextLayout {
                width: 123.0,
                height: 45.0,
                content_width: 123.0,
                content_height: 45.0,
                baseline: 36.0,
                direction: request.data.paragraph.direction,
                auto_resize: request.data.auto_resize,
                lines: Vec::new(),
                decorations: Vec::new(),
                truncated: false,
                font_generation: catalog.generation(),
                content_hash: 42,
            }
        }
    }
    let custom = TextEngine::with_backend(Box::new(DummyBackend), 4);
    let m = custom.measure_text(&data, None, None);
    assert_eq!((m.width, m.height), (123.0, 45.0));
}

#[test]
fn large_2000_char_paragraph_perf_and_cache_speedup() {
    let engine = shared_engine();
    let sentence = "Anakot Studio renders multi-span rich vector text with accurate shaping, balanced wrapping, and skrifa outlines. ";
    let mut big = String::with_capacity(2200);
    while big.len() < 2050 {
        big.push_str(sentence);
    }
    assert!(big.len() >= 2000);

    let mut data = make_text(&big, 16.0);
    data.auto_resize = TextAutoResize::Height;
    data.runs.push(StyleRun {
        start: 0,
        end: 200,
        style: RunStyle {
            font_size: 18.0,
            font_weight: 700,
            decoration: TextDecoration::Underline,
            ..RunStyle::default()
        },
    });
    data.runs.push(StyleRun {
        start: 500,
        end: 900,
        style: RunStyle {
            font_size: 16.0,
            font_style: TextFontStyle::Italic,
            ..RunStyle::default()
        },
    });

    let t0 = Instant::now();
    let cold = engine.layout(&data, Some(640.0), None);
    let cold_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let t1 = Instant::now();
    let warm = engine.layout(&data, Some(640.0), None);
    let warm_ms = t1.elapsed().as_secs_f64() * 1000.0;

    assert!(Arc::ptr_eq(&cold, &warm));
    assert!(cold.line_count() >= 15);
    assert!(cold.glyph_count() >= 1900);
    assert!(cold.width.is_finite() && cold.height.is_finite());
    assert!(
        warm_ms < cold_ms.max(1.0),
        "warm cache hit ({warm_ms:.3}ms) should be faster than cold layout ({cold_ms:.3}ms)"
    );
    eprintln!(
        "2000-char rich paragraph: lines={}, glyphs={}, cold={cold_ms:.2}ms, warm={warm_ms:.4}ms",
        cold.line_count(),
        cold.glyph_count()
    );
}
