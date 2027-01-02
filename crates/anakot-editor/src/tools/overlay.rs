//! GPU overlay renderer drawing tool selection boxes, resize/rotate/parametric
//! handles, marquee rects, snap guides, pen/pencil preview geometry, ghost
//! midpoints, and dimension/angle pills via `UiBatchRenderer` and `TextRenderer`.

use crate::tools::handles::HandleHit;
use crate::tools::snap::{DimensionPill, SnapGuide, SnapGuideKind, SnapOrientation};
use crate::tools::ToolCursor;
use anakot_gpu::{UiBatchRenderer, UiRect};
use anakot_ui::{TextAlign, TextRenderer, TextStyle};

/// Rendered handle marker in stage coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayHandle {
    pub pos: [f32; 2],
    pub hit: HandleHit,
}

/// Rendered pen/vector-edit vertex marker in stage coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayVertex {
    pub pos: [f32; 2],
    pub selected: bool,
    pub is_control_handle: bool,
}

/// Transient per-frame overlay description produced by `ToolController`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolOverlay {
    /// Active selection rectangle `[x, y, w, h]` in stage coords.
    pub selection_box: Option<[f32; 4]>,
    pub handles: Vec<OverlayHandle>,
    pub marquee_rect: Option<[f32; 4]>,
    pub snap_guides: Vec<SnapGuide>,
    pub preview_segments: Vec<([f32; 2], [f32; 2])>,
    pub preview_vertices: Vec<OverlayVertex>,
    pub ghost_midpoint: Option<[f32; 2]>,
    pub pill: Option<DimensionPill>,
    pub cursor: ToolCursor,
    pub onion_prev_alpha: f32,
    pub onion_next_alpha: f32,
}

impl ToolOverlay {
    pub fn clear_transient(&mut self) {
        self.marquee_rect = None;
        self.snap_guides.clear();
        self.preview_segments.clear();
        self.preview_vertices.clear();
        self.ghost_midpoint = None;
        self.pill = None;
    }
}

/// Diagnostic counts used by unit tests to verify overlay emission headlessly.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OverlayPrimitiveSummary {
    pub line_count: usize,
    pub rect_count: usize,
    pub circle_count: usize,
    pub has_pill: bool,
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn overlay_primitive_summary(data: &ToolOverlay) -> OverlayPrimitiveSummary {
    let mut lines = data.snap_guides.len() + data.preview_segments.len();
    let mut rects = usize::from(data.selection_box.is_some()) + usize::from(data.marquee_rect.is_some());
    let mut circles = data.preview_vertices.len() + usize::from(data.ghost_midpoint.is_some());
    for h in &data.handles {
        match h.hit {
            HandleHit::Resize(_) => rects += 1,
            HandleHit::Rotate(_) | HandleHit::Parametric(_) => circles += 1,
            HandleHit::None => {}
        }
    }
    if data.selection_box.is_some() {
        lines += 4;
    }
    OverlayPrimitiveSummary {
        line_count: lines,
        rect_count: rects,
        circle_count: circles,
        has_pill: data.pill.is_some(),
    }
}

/// Render `data` onto `StudioRenderer::ui_overlay` mapped inside `stage_rect`.
pub fn render_tool_overlay(
    data: &ToolOverlay,
    stage_rect: UiRect,
    stage_scale: f32,
    ui: &mut UiBatchRenderer,
    text: &mut TextRenderer,
) {
    let s = if stage_scale.is_finite() && stage_scale > 1e-4 {
        stage_scale
    } else {
        1.0
    };
    let to_screen = |x: f32, y: f32| -> [f32; 2] { [stage_rect.x + x * s, stage_rect.y + y * s] };

    ui.push_clip(stage_rect);

    // 1. Snap guides
    for g in &data.snap_guides {
        let color = match g.kind {
            SnapGuideKind::StageCenter | SnapGuideKind::EqualSpacing => [0.95, 0.35, 0.55, 0.90],
            SnapGuideKind::StageThirds | SnapGuideKind::SafeArea => [0.65, 0.68, 0.85, 0.45],
            SnapGuideKind::LayoutGrid => [0.95, 0.45, 0.30, 0.55],
            SnapGuideKind::SiblingEdge | SnapGuideKind::SiblingCenter => [0.25, 0.72, 0.98, 0.90],
            SnapGuideKind::PixelGrid => [0.75, 0.75, 0.80, 0.25],
        };
        let (p0, p1) = match g.orientation {
            SnapOrientation::Vertical => (
                to_screen(g.position as f32, g.span[0] as f32),
                to_screen(g.position as f32, g.span[1] as f32),
            ),
            SnapOrientation::Horizontal => (
                to_screen(g.span[0] as f32, g.position as f32),
                to_screen(g.span[1] as f32, g.position as f32),
            ),
        };
        ui.push_line(p0, p1, 1.0, color);
    }

    // 2. Preview segments (Pen / Pencil / Vector Edit handles)
    for &(a, b) in &data.preview_segments {
        ui.push_line(
            to_screen(a[0], a[1]),
            to_screen(b[0], b[1]),
            1.5,
            [0.32, 0.66, 0.98, 0.95],
        );
    }

    // 3. Selection bounding box
    if let Some([x, y, w, h]) = data.selection_box {
        let p0 = to_screen(x, y);
        let sr = UiRect::new(p0[0], p0[1], w * s, h * s);
        ui.push_rounded_rect(
            sr,
            [0.0, 0.0, 0.0, 0.0],
            0.0,
            [0.32, 0.66, 0.98, 0.95],
            1.25,
        );
    }

    // 4. Handles
    for hp in &data.handles {
        let sp = to_screen(hp.pos[0], hp.pos[1]);
        match hp.hit {
            HandleHit::Resize(_) => {
                let sz = 8.0;
                ui.push_rounded_rect(
                    UiRect::new(sp[0] - sz * 0.5, sp[1] - sz * 0.5, sz, sz),
                    [1.0, 1.0, 1.0, 1.0],
                    1.5,
                    [0.20, 0.52, 0.95, 1.0],
                    1.25,
                );
            }
            HandleHit::Parametric(_) => {
                ui.push_circle(
                    sp[0],
                    sp[1],
                    4.0,
                    [1.0, 1.0, 1.0, 1.0],
                    [0.95, 0.45, 0.25, 1.0],
                    1.5,
                );
            }
            HandleHit::Rotate(_) => {
                ui.push_circle(
                    sp[0],
                    sp[1],
                    3.5,
                    [0.20, 0.52, 0.95, 0.25],
                    [0.32, 0.66, 0.98, 0.70],
                    1.0,
                );
            }
            HandleHit::None => {}
        }
    }

    // 5. Pen / Vector edit vertices and ghost midpoint
    for v in &data.preview_vertices {
        let sp = to_screen(v.pos[0], v.pos[1]);
        if v.is_control_handle {
            ui.push_circle(
                sp[0],
                sp[1],
                3.5,
                [1.0, 1.0, 1.0, 1.0],
                [0.55, 0.55, 0.65, 1.0],
                1.2,
            );
        } else {
            let fill = if v.selected {
                [0.20, 0.52, 0.95, 1.0]
            } else {
                [1.0, 1.0, 1.0, 1.0]
            };
            ui.push_circle(sp[0], sp[1], 4.5, fill, [0.20, 0.52, 0.95, 1.0], 1.5);
        }
    }
    if let Some(mp) = data.ghost_midpoint {
        let sp = to_screen(mp[0], mp[1]);
        ui.push_circle(
            sp[0],
            sp[1],
            4.0,
            [0.32, 0.66, 0.98, 0.35],
            [0.32, 0.66, 0.98, 0.95],
            1.2,
        );
    }

    // 6. Marquee box
    if let Some([x, y, w, h]) = data.marquee_rect {
        let p0 = to_screen(x, y);
        ui.push_rounded_rect(
            UiRect::new(p0[0], p0[1], w * s, h * s),
            [0.20, 0.52, 0.95, 0.14],
            2.0,
            [0.32, 0.66, 0.98, 0.85],
            1.0,
        );
    }

    // 7. Dimension / angle pill
    if let Some(pill) = &data.pill {
        let sp = to_screen(pill.position[0] as f32, pill.position[1] as f32);
        let style = TextStyle::ui(11.0, [0.97, 0.98, 1.0, 1.0]).with_align(TextAlign::Center);
        let (tw, _) = text.measure_line(&pill.text, style);
        let pw = (tw + 14.0).max(40.0);
        let ph = 20.0;
        let rect = UiRect::new(
            (sp[0] - pw * 0.5).clamp(stage_rect.x + 4.0, (stage_rect.x + stage_rect.w - pw - 4.0).max(stage_rect.x + 4.0)),
            (sp[1] + 10.0).clamp(stage_rect.y + 4.0, (stage_rect.y + stage_rect.h - ph - 4.0).max(stage_rect.y + 4.0)),
            pw,
            ph,
        );
        ui.push_rounded_rect(rect, [0.10, 0.11, 0.16, 0.92], 5.0, [0.32, 0.66, 0.98, 0.65], 1.0);
        text.draw_label(ui, rect, &pill.text, style);
    }

    ui.pop_clip();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::handles::ResizeHandle;

    #[test]
    fn overlay_summary_counts_all_elements() {
        let overlay = ToolOverlay {
            selection_box: Some([10.0, 20.0, 100.0, 60.0]),
            handles: vec![
                OverlayHandle {
                    pos: [10.0, 20.0],
                    hit: HandleHit::Resize(ResizeHandle::Nw),
                },
                OverlayHandle {
                    pos: [110.0, 80.0],
                    hit: HandleHit::Resize(ResizeHandle::Se),
                },
                OverlayHandle {
                    pos: [128.0, 98.0],
                    hit: HandleHit::Rotate(crate::tools::handles::RotateCorner::Se),
                },
            ],
            marquee_rect: Some([0.0, 0.0, 40.0, 30.0]),
            snap_guides: vec![SnapGuide {
                orientation: SnapOrientation::Vertical,
                position: 50.0,
                span: [0.0, 100.0],
                kind: SnapGuideKind::StageCenter,
            }],
            preview_segments: vec![([0.0, 0.0], [50.0, 50.0])],
            preview_vertices: vec![OverlayVertex {
                pos: [0.0, 0.0],
                selected: true,
                is_control_handle: false,
            }],
            ghost_midpoint: Some([25.0, 25.0]),
            pill: Some(DimensionPill {
                position: [60.0, 80.0],
                text: "100 × 60".into(),
            }),
            cursor: ToolCursor::NwseResize,
            onion_prev_alpha: 0.34,
            onion_next_alpha: 0.34,
        };
        let s = overlay_primitive_summary(&overlay);
        assert_eq!(s.line_count, 6);
        assert_eq!(s.rect_count, 4);
        assert_eq!(s.circle_count, 3);
        assert!(s.has_pill);
    }
}
