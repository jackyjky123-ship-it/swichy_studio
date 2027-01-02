//! Typography design panel (`text.*`): searchable `FontCatalog` picker, weight,
//! style, dynamic `skrifa` variable axes, size, tracking, line height, paragraph
//! spacing/indent, align/justify/valign/direction, lists, wrap style, auto-resize,
//! max-lines/ellipsis, decoration, and text case.

use crate::ui_design::{
    clamp_finite_f32, clamp_finite_f64, draw_card_header, draw_labeled_scrubber, draw_mode_pills,
    draw_pill_toggle_row, DesignPanelAction, DesignPanelState,
};
use anakot_core::text_style::TextFontStyle;
use anakot_core::{
    NodeKind, TextAutoResize, TextCase, TextDecoration, TextHorizontalAlign, TextListStyle,
    TextVerticalAlign, TextWrapStyle, VectorNode, VectorNodeId, VectorTextDirection,
};
use anakot_gpu::{UiBatchRenderer, UiRect};
use anakot_text::{FontAxisInfo, FontFamilySummary};
use anakot_ui::{
    draw_text_button, draw_text_input, ButtonTone, HitMap, Icon, InputState, TextRenderer,
};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

fn run_style_cmd(
    node_id: VectorNodeId,
    range: Option<(usize, usize)>,
    mut fields: Map<String, Value>,
) -> DesignPanelAction {
    fields.insert("nodeId".into(), json!(node_id));
    if let Some((start, end)) = range {
        fields.insert("start".into(), json!(start));
        fields.insert("end".into(), json!(end));
    }
    DesignPanelAction::command("text.set_run_style", Value::Object(fields))
}

pub fn action_set_font_family(
    node_id: VectorNodeId,
    range: Option<(usize, usize)>,
    family: &str,
) -> DesignPanelAction {
    let mut m = Map::new();
    m.insert("fontFamily".into(), json!(family));
    run_style_cmd(node_id, range, m)
}

pub fn action_set_font_size(
    node_id: VectorNodeId,
    range: Option<(usize, usize)>,
    font_size: f64,
) -> DesignPanelAction {
    let mut m = Map::new();
    m.insert(
        "fontSize".into(),
        json!(clamp_finite_f64(font_size, 1.0, 512.0, 24.0)),
    );
    run_style_cmd(node_id, range, m)
}

pub fn action_set_font_weight(
    node_id: VectorNodeId,
    range: Option<(usize, usize)>,
    font_weight: u16,
) -> DesignPanelAction {
    let mut m = Map::new();
    m.insert("fontWeight".into(), json!(font_weight.clamp(100, 900)));
    run_style_cmd(node_id, range, m)
}

pub fn action_set_font_style(
    node_id: VectorNodeId,
    range: Option<(usize, usize)>,
    font_style: TextFontStyle,
) -> DesignPanelAction {
    let mut m = Map::new();
    m.insert("fontStyle".into(), json!(font_style));
    run_style_cmd(node_id, range, m)
}

pub fn action_set_tracking(
    node_id: VectorNodeId,
    range: Option<(usize, usize)>,
    tracking: f64,
) -> DesignPanelAction {
    let mut m = Map::new();
    m.insert(
        "tracking".into(),
        json!(clamp_finite_f64(tracking, -200.0, 400.0, 0.0)),
    );
    run_style_cmd(node_id, range, m)
}

pub fn action_set_line_height(
    node_id: VectorNodeId,
    range: Option<(usize, usize)>,
    line_height: f64,
) -> DesignPanelAction {
    let mut m = Map::new();
    m.insert(
        "lineHeight".into(),
        json!(clamp_finite_f64(line_height, 0.5, 5.0, 1.2)),
    );
    run_style_cmd(node_id, range, m)
}

pub fn action_set_decoration(
    node_id: VectorNodeId,
    range: Option<(usize, usize)>,
    decoration: TextDecoration,
) -> DesignPanelAction {
    let mut m = Map::new();
    m.insert("decoration".into(), json!(decoration));
    run_style_cmd(node_id, range, m)
}

pub fn action_set_text_case(
    node_id: VectorNodeId,
    range: Option<(usize, usize)>,
    text_case: TextCase,
) -> DesignPanelAction {
    let mut m = Map::new();
    m.insert("textCase".into(), json!(text_case));
    run_style_cmd(node_id, range, m)
}

pub fn action_set_variable_axes(
    node_id: VectorNodeId,
    range: Option<(usize, usize)>,
    axes: BTreeMap<String, f32>,
) -> DesignPanelAction {
    let clean: BTreeMap<String, f32> = axes
        .into_iter()
        .map(|(k, v)| (k, clamp_finite_f32(v, -10_000.0, 10_000.0, 0.0)))
        .collect();
    let mut m = Map::new();
    m.insert("variableAxes".into(), json!(clean));
    run_style_cmd(node_id, range, m)
}

pub fn action_set_paragraph_field(
    node_id: VectorNodeId,
    key: &str,
    value: Value,
) -> DesignPanelAction {
    let mut m = Map::new();
    m.insert("nodeId".into(), json!(node_id));
    m.insert(key.into(), value);
    DesignPanelAction::command("text.set_paragraph", Value::Object(m))
}

pub fn action_set_auto_resize(
    node_id: VectorNodeId,
    auto_resize: TextAutoResize,
) -> DesignPanelAction {
    DesignPanelAction::command(
        "text.set_auto_resize",
        json!({ "nodeId": node_id, "autoResize": auto_resize }),
    )
}

/// Filter font families case-insensitively by `query` (capped for compact rendering).
pub fn filter_font_families<'a>(
    summaries: &'a [FontFamilySummary],
    query: &str,
    limit: usize,
) -> Vec<&'a FontFamilySummary> {
    let q = query.trim().to_ascii_lowercase();
    summaries
        .iter()
        .filter(|s| q.is_empty() || s.family.to_ascii_lowercase().contains(&q))
        .take(limit)
        .collect()
}

/// Render the Typography panel for a `NodeKind::Text` node.
#[allow(clippy::too_many_arguments)]
pub fn render_typography_panel(
    node: &VectorNode,
    selected_range: Option<(usize, usize)>,
    font_summaries: &[FontFamilySummary],
    variable_axes: &[FontAxisInfo],
    ui_state: &mut DesignPanelState,
    x: f32,
    mut y: f32,
    w: f32,
    scroll_view: UiRect,
    ui: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    hits: &mut HitMap,
    input: &mut InputState,
) -> (f32, DesignPanelAction) {
    let NodeKind::Text { data } = &node.kind else {
        return (y, DesignPanelAction::None);
    };
    let in_scroll = scroll_view.contains(input.mouse_pos[0], input.mouse_pos[1]);
    let mut action = DesignPanelAction::None;
    let ix = x + 6.0;
    let iw = (w - 12.0).max(60.0);
    let bs = &data.base_style;
    let para = &data.paragraph;

    y = draw_card_header(ui, text, x, y, w, Icon::TextLayer, "Typography");

    // Searchable font picker trigger + expandable filtered list.
    if draw_text_button(
        ui,
        text,
        hits,
        input,
        "design:type:font_trigger",
        UiRect::new(ix, y, iw, 24.0),
        &bs.font_family,
        Some(Icon::Search),
        if ui_state.font_search_open {
            ButtonTone::Active
        } else {
            ButtonTone::Filled
        },
        5.0,
        8,
    )
    .clicked
        && in_scroll
    {
        ui_state.font_search_open = !ui_state.font_search_open;
        if ui_state.font_search_open {
            action = DesignPanelAction::OpenFontSearch { node_id: node.id };
        }
    }
    y += 28.0;

    if ui_state.font_search_open {
        let _ = draw_text_input(
            ui,
            text,
            hits,
            input,
            "design:type:font_search",
            UiRect::new(ix, y, iw, 22.0),
            &mut ui_state.font_search_query,
            "Search fonts…",
            false,
            ui_state.time_sec,
            8,
        );
        y += 26.0;
        let matches = filter_font_families(font_summaries, &ui_state.font_search_query.text, 6);
        for (idx, fam) in matches.iter().enumerate() {
            let active = fam.family == bs.font_family;
            if draw_text_button(
                ui,
                text,
                hits,
                input,
                &format!("design:type:font_opt:{idx}"),
                UiRect::new(ix, y, iw, 22.0),
                &fam.family,
                None,
                if active {
                    ButtonTone::Active
                } else {
                    ButtonTone::Subtle
                },
                4.0,
                8,
            )
            .clicked
                && in_scroll
            {
                action = action_set_font_family(node.id, selected_range, &fam.family);
                ui_state.font_search_open = false;
            }
            y += 24.0;
        }
        y += 2.0;
    }

    let (sz, ny) = draw_labeled_scrubber(
        ui, text, hits, input, ui_state, in_scroll, "design:type:size",
        ix, y, iw, "Size", &format!("{:.1}px", bs.font_size), bs.font_size, 4.0, 256.0,
    );
    y = ny;
    if let Some(v) = sz {
        action = action_set_font_size(node.id, selected_range, v);
    }

    let (wt, ny) = draw_labeled_scrubber(
        ui, text, hits, input, ui_state, in_scroll, "design:type:weight",
        ix, y, iw, "Weight", &format!("{}", bs.font_weight), f64::from(bs.font_weight), 100.0, 900.0,
    );
    y = ny;
    if let Some(v) = wt {
        let snapped = ((v / 100.0).round() as u16) * 100;
        action = action_set_font_weight(node.id, selected_range, snapped);
    }

    let (fs, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:type:style", ix, y, iw, "Style",
        &[
            (TextFontStyle::Normal, "Reg"),
            (TextFontStyle::Italic, "Italic"),
            (TextFontStyle::Oblique, "Obl"),
        ],
        bs.font_style,
    );
    y = ny;
    if let Some(s) = fs {
        action = action_set_font_style(node.id, selected_range, s);
    }

    for (idx, axis) in variable_axes.iter().take(6).enumerate() {
        let cur = bs
            .variable_axes
            .get(&axis.tag)
            .copied()
            .unwrap_or(axis.default_value);
        let (nv, ny) = draw_labeled_scrubber(
            ui, text, hits, input, ui_state, in_scroll,
            &format!("design:type:axis:{idx}"),
            ix, y, iw, &axis.name, &format!("{cur:.1}"),
            f64::from(cur), f64::from(axis.min_value), f64::from(axis.max_value),
        );
        y = ny;
        if let Some(v) = nv {
            let mut axes = bs.variable_axes.clone();
            axes.insert(axis.tag.clone(), v as f32);
            action = action_set_variable_axes(node.id, selected_range, axes);
        }
    }

    let (tr, ny) = draw_labeled_scrubber(
        ui, text, hits, input, ui_state, in_scroll, "design:type:tracking",
        ix, y, iw, "Tracking", &format!("{:+.1}", bs.tracking), bs.tracking, -50.0, 100.0,
    );
    y = ny;
    if let Some(v) = tr {
        action = action_set_tracking(node.id, selected_range, v);
    }

    let (lh, ny) = draw_labeled_scrubber(
        ui, text, hits, input, ui_state, in_scroll, "design:type:line_height",
        ix, y, iw, "Line Height", &format!("{:.2}x", bs.line_height), bs.line_height, 0.5, 3.0,
    );
    y = ny;
    if let Some(v) = lh {
        action = action_set_line_height(node.id, selected_range, v);
    }

    let (dec, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:type:deco", ix, y, iw, "Decoration",
        &[
            (TextDecoration::None, "None"),
            (TextDecoration::Underline, "Under"),
            (TextDecoration::Strikethrough, "Strike"),
        ],
        bs.decoration,
    );
    y = ny;
    if let Some(d) = dec {
        action = action_set_decoration(node.id, selected_range, d);
    }

    let (tc, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:type:case", ix, y, iw, "Case",
        &[
            (TextCase::Original, "Aa"),
            (TextCase::Upper, "AA"),
            (TextCase::Lower, "aa"),
            (TextCase::Title, "Ti"),
            (TextCase::SmallCaps, "sc"),
        ],
        bs.text_case,
    );
    y = ny;
    if let Some(c) = tc {
        action = action_set_text_case(node.id, selected_range, c);
    }

    let (al, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:type:align", ix, y, iw, "Align",
        &[
            (TextHorizontalAlign::Left, "L"),
            (TextHorizontalAlign::Center, "C"),
            (TextHorizontalAlign::Right, "R"),
            (TextHorizontalAlign::Justified, "J"),
        ],
        para.align,
    );
    y = ny;
    if let Some(a) = al {
        action = action_set_paragraph_field(node.id, "align", json!(a));
    }

    let (val, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:type:valign", ix, y, iw, "Vertical Align",
        &[
            (TextVerticalAlign::Top, "Top"),
            (TextVerticalAlign::Middle, "Mid"),
            (TextVerticalAlign::Bottom, "Bot"),
        ],
        para.valign,
    );
    y = ny;
    if let Some(v) = val {
        action = action_set_paragraph_field(node.id, "valign", json!(v));
    }

    let (dir, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:type:dir", ix, y, iw, "Direction",
        &[
            (VectorTextDirection::Horizontal, "Horiz"),
            (VectorTextDirection::Vertical, "Vert"),
        ],
        para.direction,
    );
    y = ny;
    if let Some(d) = dir {
        action = action_set_paragraph_field(node.id, "direction", json!(d));
    }

    let (lst, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:type:list", ix, y, iw, "List",
        &[
            (TextListStyle::None, "None"),
            (TextListStyle::Bullet, "Bullet"),
            (TextListStyle::Numbered, "1.2."),
        ],
        para.list_style,
    );
    y = ny;
    if let Some(l) = lst {
        action = action_set_paragraph_field(node.id, "listStyle", json!(l));
    }

    let (wrap, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:type:wrap", ix, y, iw, "Wrap",
        &[
            (TextWrapStyle::Normal, "Normal"),
            (TextWrapStyle::Balance, "Balance"),
        ],
        para.wrap_style,
    );
    y = ny;
    if let Some(ws) = wrap {
        action = action_set_paragraph_field(node.id, "wrapStyle", json!(ws));
    }

    let (ps, ny) = draw_labeled_scrubber(
        ui, text, hits, input, ui_state, in_scroll, "design:type:para_space",
        ix, y, iw, "Paragraph Spacing", &format!("{:.0}px", para.spacing), para.spacing, 0.0, 200.0,
    );
    y = ny;
    if let Some(v) = ps {
        action = action_set_paragraph_field(node.id, "spacing", json!(clamp_finite_f64(v, 0.0, 1000.0, 0.0)));
    }

    let (ar, ny) = draw_mode_pills(
        ui, text, hits, input, in_scroll, "design:type:auto_resize", ix, y, iw, "Auto Resize",
        &[
            (TextAutoResize::WidthAndHeight, "Auto W+H"),
            (TextAutoResize::Height, "Auto H"),
            (TextAutoResize::None, "Fixed"),
        ],
        data.auto_resize,
    );
    y = ny;
    if let Some(r) = ar {
        action = action_set_auto_resize(node.id, r);
    }

    let (ml_tog, ny) = draw_pill_toggle_row(
        ui, text, hits, input, in_scroll, "design:type:max_lines_tog",
        ix, y, iw, "Limit Max Lines", para.max_lines.is_some(),
    );
    y = ny;
    if let Some(enable) = ml_tog {
        action = action_set_paragraph_field(
            node.id,
            "maxLines",
            if enable { json!(2) } else { Value::Null },
        );
    }
    if let Some(ml) = para.max_lines {
        let (nv, ny) = draw_labeled_scrubber(
            ui, text, hits, input, ui_state, in_scroll, "design:type:max_lines",
            ix, y, iw, "Max Lines", &format!("{ml}"), f64::from(ml), 1.0, 24.0,
        );
        y = ny;
        if let Some(v) = nv {
            action = action_set_paragraph_field(node.id, "maxLines", json!(v.round().max(1.0) as u32));
        }
    }

    let (ell, ny) = draw_pill_toggle_row(
        ui, text, hits, input, in_scroll, "design:type:ellipsis",
        ix, y, iw, "Ellipsis Truncation", para.ellipsis,
    );
    y = ny;
    if let Some(e) = ell {
        action = action_set_paragraph_field(node.id, "ellipsis", json!(e));
    }

    (y + 4.0, action)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_design::test_util::{add_root_node, exec_action, make_manifest};
    use anakot_core::{SceneSelection, VectorTextData};

    #[test]
    fn every_typography_panel_action_dispatches_cleanly() {
        let mut m = make_manifest();
        let id = add_root_node(
            &mut m,
            "Title",
            NodeKind::Text {
                data: VectorTextData {
                    characters: "Hello World".into(),
                    ..VectorTextData::default()
                },
            },
            200.0,
            60.0,
        );
        let mut sel = SceneSelection::single(id);

        exec_action(&mut m, &mut sel, action_set_font_family(id, None, "Inter"));
        exec_action(&mut m, &mut sel, action_set_font_size(id, Some((0, 5)), 48.0));
        exec_action(&mut m, &mut sel, action_set_font_weight(id, Some((0, 5)), 700));
        exec_action(&mut m, &mut sel, action_set_font_style(id, None, TextFontStyle::Italic));
        exec_action(&mut m, &mut sel, action_set_tracking(id, None, 2.5));
        exec_action(&mut m, &mut sel, action_set_line_height(id, None, 1.4));
        exec_action(&mut m, &mut sel, action_set_decoration(id, None, TextDecoration::Underline));
        exec_action(&mut m, &mut sel, action_set_text_case(id, None, TextCase::Upper));
        exec_action(
            &mut m,
            &mut sel,
            action_set_variable_axes(id, None, BTreeMap::from([("wght".into(), 650.0)])),
        );
        exec_action(&mut m, &mut sel, action_set_paragraph_field(id, "align", json!(TextHorizontalAlign::Justified)));
        exec_action(&mut m, &mut sel, action_set_paragraph_field(id, "valign", json!(TextVerticalAlign::Middle)));
        exec_action(&mut m, &mut sel, action_set_paragraph_field(id, "direction", json!(VectorTextDirection::Vertical)));
        exec_action(&mut m, &mut sel, action_set_paragraph_field(id, "wrapStyle", json!(TextWrapStyle::Balance)));
        exec_action(&mut m, &mut sel, action_set_paragraph_field(id, "listStyle", json!(TextListStyle::Bullet)));
        exec_action(&mut m, &mut sel, action_set_paragraph_field(id, "spacing", json!(14.0)));
        exec_action(&mut m, &mut sel, action_set_paragraph_field(id, "maxLines", json!(3)));
        exec_action(&mut m, &mut sel, action_set_paragraph_field(id, "ellipsis", json!(true)));
        exec_action(&mut m, &mut sel, action_set_auto_resize(id, TextAutoResize::Height));

        if let NodeKind::Text { data } = &m.scene.get(id).unwrap().kind {
            assert_eq!(data.base_style.font_family, "Inter");
            assert_eq!(data.paragraph.max_lines, Some(3));
            assert!(data.paragraph.ellipsis);
            assert_eq!(data.auto_resize, TextAutoResize::Height);
            assert_eq!(data.runs.len(), 1);
        } else {
            panic!("expected Text");
        }

        let fams = vec![
            FontFamilySummary {
                family: "Inter".into(),
                weights: vec![400, 700],
                styles: vec![TextFontStyle::Normal],
                monospaced: false,
                has_variable_axes: true,
            },
            FontFamilySummary {
                family: "Noto Sans Thai".into(),
                weights: vec![400],
                styles: vec![TextFontStyle::Normal],
                monospaced: false,
                has_variable_axes: false,
            },
        ];
        assert_eq!(filter_font_families(&fams, "thai", 10).len(), 1);
    }
}
