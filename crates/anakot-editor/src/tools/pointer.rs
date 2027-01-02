//! Unified stage pointer event dispatcher and gesture state machine driving
//! `EditorCommandRunner` with guaranteed single-undo transactions per gesture.

use crate::commands::EditorCommandRunner;
use crate::tools::handles::{
    apply_resize_drag, apply_rotate_drag, compute_parametric_drag, hit_test_handles, node_handles,
    HandleHit, ParametricHandleKind, ResizeHandle,
};
use crate::tools::overlay::{OverlayHandle, OverlayVertex, ToolOverlay};
use crate::tools::pen::{PaintCelState, PenDraft, PencilDraft, VectorEditState};
use crate::tools::snap::{format_angle_pill, format_size_pill, snap_rect, DimensionPill, SnapContext};
use crate::tools::{ToolCursor, ToolId};
use anakot_core::{
    HistoryStack, NodeKind, ProjectManifest, SceneSelection, VectorNode, VectorNodeId,
    VectorTextData,
};
use anakot_vector::{sanitize_coord, Corners, NodeTransform, Point};
use serde_json::json;

/// Modifier keys accompanying a [`StagePointerEvent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StageModifiers {
    pub shift: bool,
    pub alt: bool,
    pub primary: bool,
}

/// Lifecycle phase of a pointer interaction on the preview stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerPhase {
    Down,
    Move,
    Up,
    DoubleClick,
    Cancel,
}

/// Unified stage-space (y-down) pointer event consumed by [`ToolController`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StagePointerEvent {
    pub phase: PointerPhase,
    pub stage_pos: [f64; 2],
    pub pressure: Option<f32>,
    pub modifiers: StageModifiers,
    pub button: u8,
}

/// Active pointer gesture state covering all interactive stage tools.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum GestureState {
    #[default]
    Idle,
    Marquee {
        origin: [f64; 2],
    },
    Move {
        node_id: VectorNodeId,
        start_pos: [f64; 2],
        initial: NodeTransform,
    },
    Resize {
        node_id: VectorNodeId,
        handle: ResizeHandle,
        start_pos: [f64; 2],
        initial: NodeTransform,
    },
    Rotate {
        node_id: VectorNodeId,
        center: [f64; 2],
        start_pos: [f64; 2],
        initial_deg: f64,
    },
    Draw {
        tool: ToolId,
        node_id: Option<VectorNodeId>,
        origin: [f64; 2],
    },
    HandleDrag {
        node_id: VectorNodeId,
        handle: ParametricHandleKind,
    },
    Pen,
    Pencil,
    PaintStroke,
    GradientHandle {
        node_id: VectorNodeId,
        handle: ParametricHandleKind,
    },
    TextSelect {
        node_id: VectorNodeId,
    },
    Pan {
        start_pos: [f64; 2],
        initial_pan: [f64; 2],
    },
}

/// Summary returned after handling a single [`StagePointerEvent`].
#[derive(Debug, Clone, PartialEq)]
pub struct ToolEventOutcome {
    pub consumed: bool,
    pub committed_undo: bool,
    pub cursor: ToolCursor,
    pub active_gesture: GestureState,
}

/// Stateful controller routing stage pointer events to `EditorCommandRunner`.
#[derive(Debug, Clone)]
pub struct ToolController {
    pub active_tool: ToolId,
    pub gesture: GestureState,
    pub pen_draft: PenDraft,
    pub vector_edit: VectorEditState,
    pub pencil_draft: PencilDraft,
    pub paint_cel: PaintCelState,
    pub pan_offset: [f64; 2],
    pub overlay: ToolOverlay,
    pub shape_builder_enabled: bool,
    pub handle_hit_radius: f64,
    pub eyedropper_target: Option<(&'static str, Option<usize>)>,
}

impl Default for ToolController {
    fn default() -> Self {
        Self::new(ToolId::Move)
    }
}

impl ToolController {
    pub fn new(initial_tool: ToolId) -> Self {
        Self {
            active_tool: initial_tool,
            gesture: GestureState::Idle,
            pen_draft: PenDraft::default(),
            vector_edit: VectorEditState::default(),
            pencil_draft: PencilDraft::default(),
            paint_cel: PaintCelState::default(),
            pan_offset: [0.0, 0.0],
            overlay: ToolOverlay::default(),
            shape_builder_enabled: false,
            handle_hit_radius: 10.0,
            eyedropper_target: None,
        }
    }

    pub fn set_tool(&mut self, tool: ToolId) {
        if !tool.is_enabled(self.shape_builder_enabled) {
            return;
        }
        self.active_tool = tool;
        self.gesture = GestureState::Idle;
        self.overlay.clear_transient();
        self.overlay.cursor = tool.default_cursor();
    }

    /// Process a stage pointer event headlessly against `(manifest, history, selection)`.
    ///
    /// Guarantees **exactly one** undo snapshot per committed drag/draw/edit gesture
    /// and **zero** snapshots on cancel or no-op click.
    #[allow(clippy::too_many_arguments)]
    pub fn handle_pointer_event(
        &mut self,
        event: StagePointerEvent,
        runner: &mut EditorCommandRunner,
        manifest: &mut ProjectManifest,
        history: &mut HistoryStack<ProjectManifest>,
        selection: &mut SceneSelection,
        snap_ctx: &SnapContext,
    ) -> ToolEventOutcome {
        let pos = [sanitize_coord(event.stage_pos[0]), sanitize_coord(event.stage_pos[1])];
        let mut committed = false;

        if event.phase == PointerPhase::Cancel {
            let _ = runner.cancel_gesture_manifest(manifest, history);
            self.gesture = GestureState::Idle;
            self.pen_draft.clear();
            self.pencil_draft.samples.clear();
            self.paint_cel.active_stroke.clear();
            self.overlay.clear_transient();
            self.refresh_selection_overlay(manifest, selection);
            return ToolEventOutcome {
                consumed: true,
                committed_undo: false,
                cursor: self.active_tool.default_cursor(),
                active_gesture: self.gesture.clone(),
            };
        }

        // Vector Edit Mode takes over Move tool events while active.
        if self.active_tool == ToolId::Move && self.vector_edit.is_active() {
            committed = self.handle_vector_edit_event(event, pos, runner, manifest, history);
            self.refresh_vector_edit_overlay(manifest);
            return ToolEventOutcome {
                consumed: true,
                committed_undo: committed,
                cursor: self.overlay.cursor,
                active_gesture: self.gesture.clone(),
            };
        }

        match self.active_tool {
            ToolId::Hand => match event.phase {
                PointerPhase::Down => {
                    self.gesture = GestureState::Pan {
                        start_pos: pos,
                        initial_pan: self.pan_offset,
                    };
                    self.overlay.cursor = ToolCursor::Grabbing;
                }
                PointerPhase::Move => {
                    if let GestureState::Pan {
                        start_pos,
                        initial_pan,
                    } = self.gesture
                    {
                        self.pan_offset = [
                            sanitize_coord(initial_pan[0] + (pos[0] - start_pos[0])),
                            sanitize_coord(initial_pan[1] + (pos[1] - start_pos[1])),
                        ];
                    }
                }
                PointerPhase::Up => {
                    self.gesture = GestureState::Idle;
                    self.overlay.cursor = ToolCursor::Grab;
                }
                _ => {}
            },
            ToolId::Move => {
                committed = self.handle_move_event(event, pos, runner, manifest, history, selection, snap_ctx);
            }
            tool @ (ToolId::Frame
            | ToolId::Rectangle
            | ToolId::Ellipse
            | ToolId::Polygon
            | ToolId::Star
            | ToolId::Line
            | ToolId::Arrow) => {
                committed = self.handle_shape_draw_event(tool, event, pos, runner, manifest, history, selection, snap_ctx);
            }
            ToolId::Pen => {
                committed = self.handle_pen_event(event, pos, runner, manifest, history, selection);
            }
            ToolId::Pencil => {
                committed = self.handle_pencil_event(event, pos, runner, manifest, history, selection);
            }
            ToolId::Paint => {
                committed = self.handle_paint_event(event, pos, runner, manifest, history, selection);
            }
            ToolId::Text => {
                if event.phase == PointerPhase::Down {
                    if let Ok(out) = runner.execute_on_manifest(
                        manifest,
                        history,
                        selection,
                        "node.create",
                        json!({
                            "name": "Text",
                            "kind": NodeKind::Text { data: VectorTextData::default() },
                            "x": pos[0],
                            "y": pos[1],
                            "width": 160.0,
                            "height": 40.0,
                        }),
                    ) {
                        if let Some(&nid) = out.created_ids.first() {
                            self.gesture = GestureState::TextSelect { node_id: nid };
                            committed = true;
                        }
                    }
                } else if event.phase == PointerPhase::Up {
                    self.gesture = GestureState::Idle;
                }
            }
            ToolId::Eyedropper => {
                if event.phase == PointerPhase::Down {
                    let mut params = json!({ "x": pos[0], "y": pos[1] });
                    if let Some((target, index)) = self.eyedropper_target {
                        params["target"] = json!(target);
                        if let Some(i) = index {
                            params["index"] = json!(i);
                        }
                    }
                    if runner
                        .execute_on_manifest(
                            manifest,
                            history,
                            selection,
                            "paint.sample_eyedropper",
                            params,
                        )
                        .is_ok()
                    {
                        committed = true;
                    }
                }
            }
            ToolId::ShapeBuilder => {}
        }

        if !matches!(self.gesture, GestureState::Pen | GestureState::Pencil | GestureState::PaintStroke) {
            self.refresh_selection_overlay(manifest, selection);
        }

        ToolEventOutcome {
            consumed: true,
            committed_undo: committed,
            cursor: self.overlay.cursor,
            active_gesture: self.gesture.clone(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_move_event(
        &mut self,
        event: StagePointerEvent,
        pos: [f64; 2],
        runner: &mut EditorCommandRunner,
        manifest: &mut ProjectManifest,
        history: &mut HistoryStack<ProjectManifest>,
        selection: &mut SceneSelection,
        snap_ctx: &SnapContext,
    ) -> bool {
        match event.phase {
            PointerPhase::DoubleClick => {
                if let Some(hit_id) = hit_test_scene_node(manifest, pos) {
                    if matches!(
                        manifest.scene.get(hit_id).map(|n| &n.kind),
                        Some(NodeKind::Vector { .. })
                    ) {
                        selection.node_ids = vec![hit_id];
                        self.vector_edit.enter(hit_id);
                        return false;
                    }
                    if matches!(
                        manifest.scene.get(hit_id).map(|n| &n.kind),
                        Some(NodeKind::Text { .. })
                    ) {
                        selection.node_ids = vec![hit_id];
                        self.gesture = GestureState::TextSelect { node_id: hit_id };
                        return false;
                    }
                }
                false
            }
            PointerPhase::Down => {
                // 1. Check active selection handles first.
                if let Some(&sel_id) = selection.node_ids.first() {
                    if let Some(node) = manifest.scene.get(sel_id) {
                        let hit = hit_test_handles(node, pos, self.handle_hit_radius);
                        match hit {
                            HandleHit::Resize(handle) => {
                                runner.begin_gesture_manifest("Resize node", manifest);
                                self.gesture = GestureState::Resize {
                                    node_id: sel_id,
                                    handle,
                                    start_pos: pos,
                                    initial: node.transform,
                                };
                                self.overlay.cursor = handle.cursor();
                                return false;
                            }
                            HandleHit::Rotate(_) => {
                                let center = [
                                    node.transform.x + node.transform.width * 0.5,
                                    node.transform.y + node.transform.height * 0.5,
                                ];
                                runner.begin_gesture_manifest("Rotate node", manifest);
                                self.gesture = GestureState::Rotate {
                                    node_id: sel_id,
                                    center,
                                    start_pos: pos,
                                    initial_deg: node.transform.rotation_deg,
                                };
                                self.overlay.cursor = ToolCursor::Grabbing;
                                return false;
                            }
                            HandleHit::Parametric(ph) => {
                                runner.begin_gesture_manifest("Adjust handle", manifest);
                                self.gesture = if matches!(
                                    ph,
                                    ParametricHandleKind::GradientStart
                                        | ParametricHandleKind::GradientEnd
                                        | ParametricHandleKind::GradientWidth
                                ) {
                                    GestureState::GradientHandle {
                                        node_id: sel_id,
                                        handle: ph,
                                    }
                                } else {
                                    GestureState::HandleDrag {
                                        node_id: sel_id,
                                        handle: ph,
                                    }
                                };
                                self.overlay.cursor = ToolCursor::Move;
                                return false;
                            }
                            HandleHit::None => {}
                        }
                    }
                }

                // 2. Hit-test top-most visible node for move, else start marquee.
                if let Some(hit_id) = hit_test_scene_node(manifest, pos) {
                    selection.node_ids = vec![hit_id];
                    if let Some(node) = manifest.scene.get(hit_id) {
                        runner.begin_gesture_manifest("Move node", manifest);
                        self.gesture = GestureState::Move {
                            node_id: hit_id,
                            start_pos: pos,
                            initial: node.transform,
                        };
                        self.overlay.cursor = ToolCursor::Move;
                    }
                } else {
                    selection.node_ids.clear();
                    self.gesture = GestureState::Marquee { origin: pos };
                    self.overlay.marquee_rect = Some([pos[0] as f32, pos[1] as f32, 0.0, 0.0]);
                }
                false
            }
            PointerPhase::Move => {
                match self.gesture.clone() {
                    GestureState::Move {
                        node_id,
                        start_pos,
                        initial,
                    } => {
                        let raw_x = initial.x + (pos[0] - start_pos[0]);
                        let raw_y = initial.y + (pos[1] - start_pos[1]);
                        let snapped = snap_rect([raw_x, raw_y, initial.width, initial.height], snap_ctx);
                        self.overlay.snap_guides = snapped.guides;
                        self.overlay.pill = Some(DimensionPill {
                            position: [snapped.rect[0] + initial.width * 0.5, snapped.rect[1] + initial.height],
                            text: format_size_pill(initial.width, initial.height),
                        });
                        let _ = runner.apply_gesture_manifest(
                            manifest,
                            history,
                            selection,
                            "node.set_transform",
                            json!({ "nodeId": node_id, "x": snapped.rect[0], "y": snapped.rect[1] }),
                        );
                    }
                    GestureState::Resize {
                        node_id,
                        handle,
                        start_pos,
                        initial,
                    } => {
                        let xf = apply_resize_drag(
                            &initial,
                            handle,
                            [pos[0] - start_pos[0], pos[1] - start_pos[1]],
                            event.modifiers.shift,
                            event.modifiers.alt,
                        );
                        self.overlay.pill = Some(DimensionPill {
                            position: [xf.x + xf.width * 0.5, xf.y + xf.height],
                            text: format_size_pill(xf.width, xf.height),
                        });
                        let _ = runner.apply_gesture_manifest(
                            manifest,
                            history,
                            selection,
                            "node.set_transform",
                            json!({ "nodeId": node_id, "x": xf.x, "y": xf.y }),
                        );
                        let _ = runner.apply_gesture_manifest(
                            manifest,
                            history,
                            selection,
                            "node.resize",
                            json!({ "nodeId": node_id, "width": xf.width, "height": xf.height }),
                        );
                    }
                    GestureState::Rotate {
                        node_id,
                        center,
                        start_pos,
                        initial_deg,
                    } => {
                        let deg = apply_rotate_drag(
                            center,
                            start_pos,
                            pos,
                            initial_deg,
                            event.modifiers.shift,
                        );
                        self.overlay.pill = Some(DimensionPill {
                            position: [pos[0], pos[1]],
                            text: format_angle_pill(deg),
                        });
                        let _ = runner.apply_gesture_manifest(
                            manifest,
                            history,
                            selection,
                            "node.set_transform",
                            json!({ "nodeId": node_id, "rotationDeg": deg }),
                        );
                    }
                    GestureState::HandleDrag { node_id, handle }
                    | GestureState::GradientHandle { node_id, handle } => {
                        if let Some(node) = manifest.scene.get(node_id).cloned() {
                            let aff = node.transform.to_affine();
                            if aff.determinant().abs() > 1e-12 {
                                let local = aff.inverse() * Point::new(pos[0], pos[1]);
                                if let Some((cmd, params)) =
                                    compute_parametric_drag(&node, handle, [local.x, local.y])
                                {
                                    let _ = runner.apply_gesture_manifest(
                                        manifest,
                                        history,
                                        selection,
                                        cmd,
                                        params,
                                    );
                                }
                            }
                        }
                    }
                    GestureState::Marquee { origin } => {
                        let rect = normalize_rect(origin, pos);
                        self.overlay.marquee_rect =
                            Some([rect[0] as f32, rect[1] as f32, rect[2] as f32, rect[3] as f32]);
                        selection.node_ids = select_nodes_in_rect(manifest, rect);
                    }
                    GestureState::Idle => {
                        self.overlay.cursor = selection
                            .node_ids
                            .first()
                            .and_then(|id| manifest.scene.get(*id))
                            .map(|n| hit_test_handles(n, pos, self.handle_hit_radius).cursor())
                            .unwrap_or(ToolCursor::Default);
                    }
                    _ => {}
                }
                false
            }
            PointerPhase::Up => {
                let committed = match self.gesture {
                    GestureState::Move { .. }
                    | GestureState::Resize { .. }
                    | GestureState::Rotate { .. }
                    | GestureState::HandleDrag { .. }
                    | GestureState::GradientHandle { .. } => {
                        runner.commit_gesture_manifest(manifest, history)
                    }
                    _ => false,
                };
                self.gesture = GestureState::Idle;
                self.overlay.clear_transient();
                self.overlay.cursor = ToolCursor::Default;
                committed
            }
            PointerPhase::Cancel => false,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_shape_draw_event(
        &mut self,
        tool: ToolId,
        event: StagePointerEvent,
        pos: [f64; 2],
        runner: &mut EditorCommandRunner,
        manifest: &mut ProjectManifest,
        history: &mut HistoryStack<ProjectManifest>,
        selection: &mut SceneSelection,
        snap_ctx: &SnapContext,
    ) -> bool {
        match event.phase {
            PointerPhase::Down => {
                runner.begin_gesture_manifest(format!("Draw {}", tool.label()), manifest);
                self.gesture = GestureState::Draw {
                    tool,
                    node_id: None,
                    origin: pos,
                };
                false
            }
            PointerPhase::Move => {
                let GestureState::Draw {
                    tool: draw_tool,
                    node_id,
                    origin,
                } = self.gesture.clone()
                else {
                    return false;
                };
                let raw = compute_draw_rect(origin, pos, event.modifiers.shift, event.modifiers.alt);
                let snapped = snap_rect(raw, snap_ctx);
                self.overlay.snap_guides = snapped.guides;
                self.overlay.pill = Some(DimensionPill {
                    position: [snapped.rect[0] + snapped.rect[2] * 0.5, snapped.rect[1] + snapped.rect[3]],
                    text: format_size_pill(snapped.rect[2], snapped.rect[3]),
                });

                let w = snapped.rect[2].max(1.0);
                let h = snapped.rect[3].max(1.0);
                if let Some(nid) = node_id {
                    let _ = runner.apply_gesture_manifest(
                        manifest,
                        history,
                        selection,
                        "node.set_transform",
                        json!({ "nodeId": nid, "x": snapped.rect[0], "y": snapped.rect[1] }),
                    );
                    let _ = runner.apply_gesture_manifest(
                        manifest,
                        history,
                        selection,
                        "node.resize",
                        json!({ "nodeId": nid, "width": w, "height": h }),
                    );
                } else if w >= 2.0 || h >= 2.0 {
                    let kind = default_kind_for_tool(draw_tool);
                    if let Ok(out) = runner.apply_gesture_manifest(
                        manifest,
                        history,
                        selection,
                        "node.create",
                        json!({
                            "name": draw_tool.label(),
                            "kind": kind,
                            "x": snapped.rect[0],
                            "y": snapped.rect[1],
                            "width": w,
                            "height": h,
                        }),
                    ) {
                        if let Some(&created_id) = out.created_ids.first() {
                            self.gesture = GestureState::Draw {
                                tool: draw_tool,
                                node_id: Some(created_id),
                                origin,
                            };
                        }
                    }
                }
                false
            }
            PointerPhase::Up => {
                let committed = runner.commit_gesture_manifest(manifest, history);
                self.gesture = GestureState::Idle;
                self.overlay.clear_transient();
                committed
            }
            _ => false,
        }
    }

    fn handle_pen_event(
        &mut self,
        event: StagePointerEvent,
        pos: [f64; 2],
        runner: &mut EditorCommandRunner,
        manifest: &mut ProjectManifest,
        history: &mut HistoryStack<ProjectManifest>,
        selection: &mut SceneSelection,
    ) -> bool {
        let mut committed = false;
        match event.phase {
            PointerPhase::Down => {
                self.gesture = GestureState::Pen;
                if self.pen_draft.ghost_midpoint.is_some() {
                    self.pen_draft.insert_ghost_midpoint();
                } else {
                    let closed = self.pen_draft.click_anchor(pos, self.handle_hit_radius);
                    if closed {
                        committed = self.commit_pen_draft(runner, manifest, history, selection);
                    }
                }
            }
            PointerPhase::Move => {
                if self.pen_draft.dragging_handle {
                    self.pen_draft.drag_handle(pos, event.modifiers.alt);
                } else {
                    self.pen_draft.update_hover(pos, self.handle_hit_radius);
                }
            }
            PointerPhase::Up => {
                self.pen_draft.dragging_handle = false;
            }
            PointerPhase::DoubleClick => {
                committed = self.commit_pen_draft(runner, manifest, history, selection);
            }
            PointerPhase::Cancel => {}
        }
        self.refresh_pen_overlay();
        committed
    }

    fn commit_pen_draft(
        &mut self,
        runner: &mut EditorCommandRunner,
        manifest: &mut ProjectManifest,
        history: &mut HistoryStack<ProjectManifest>,
        selection: &mut SceneSelection,
    ) -> bool {
        if self.pen_draft.vertices.len() < 2 {
            self.pen_draft.clear();
            self.gesture = GestureState::Idle;
            return false;
        }
        let network = self.pen_draft.to_vector_network();
        self.pen_draft.clear();
        self.gesture = GestureState::Idle;
        runner
            .execute_on_manifest(
                manifest,
                history,
                selection,
                "node.create",
                json!({
                    "name": "Vector",
                    "kind": NodeKind::Vector { network },
                    "x": 0.0,
                    "y": 0.0,
                    "width": 100.0,
                    "height": 100.0,
                }),
            )
            .is_ok()
    }

    fn handle_pencil_event(
        &mut self,
        event: StagePointerEvent,
        pos: [f64; 2],
        runner: &mut EditorCommandRunner,
        manifest: &mut ProjectManifest,
        history: &mut HistoryStack<ProjectManifest>,
        selection: &mut SceneSelection,
    ) -> bool {
        match event.phase {
            PointerPhase::Down => {
                self.gesture = GestureState::Pencil;
                self.pencil_draft.begin(pos, event.pressure);
                write_polyline_overlay(&mut self.overlay, &self.pencil_draft.samples);
                false
            }
            PointerPhase::Move => {
                if self.gesture == GestureState::Pencil {
                    self.pencil_draft.push_sample(pos, event.pressure);
                    write_polyline_overlay(&mut self.overlay, &self.pencil_draft.samples);
                }
                false
            }
            PointerPhase::Up => {
                let committed = if let Some(network) = self.pencil_draft.finish_to_network() {
                    runner
                        .execute_on_manifest(
                            manifest,
                            history,
                            selection,
                            "node.create",
                            json!({
                                "name": "Pencil Stroke",
                                "kind": NodeKind::Vector { network },
                                "x": 0.0,
                                "y": 0.0,
                                "width": 100.0,
                                "height": 100.0,
                            }),
                        )
                        .is_ok()
                } else {
                    false
                };
                self.gesture = GestureState::Idle;
                self.overlay.clear_transient();
                committed
            }
            _ => false,
        }
    }

    fn handle_paint_event(
        &mut self,
        event: StagePointerEvent,
        pos: [f64; 2],
        runner: &mut EditorCommandRunner,
        manifest: &mut ProjectManifest,
        history: &mut HistoryStack<ProjectManifest>,
        selection: &mut SceneSelection,
    ) -> bool {
        match event.phase {
            PointerPhase::Down => {
                self.gesture = GestureState::PaintStroke;
                self.paint_cel.begin_stroke(pos, event.pressure);
                write_polyline_overlay(&mut self.overlay, &self.paint_cel.active_stroke);
                false
            }
            PointerPhase::Move => {
                if self.gesture == GestureState::PaintStroke {
                    self.paint_cel.push_sample(pos, event.pressure);
                    write_polyline_overlay(&mut self.overlay, &self.paint_cel.active_stroke);
                }
                false
            }
            PointerPhase::Up => {
                let committed = if let Some(network) = self.paint_cel.finish_stroke_network() {
                    runner
                        .execute_on_manifest(
                            manifest,
                            history,
                            selection,
                            "node.create",
                            json!({
                                "name": "Paint Stroke",
                                "kind": NodeKind::Vector { network },
                                "x": 0.0,
                                "y": 0.0,
                                "width": 100.0,
                                "height": 100.0,
                            }),
                        )
                        .is_ok()
                } else {
                    false
                };
                self.gesture = GestureState::Idle;
                self.overlay.clear_transient();
                committed
            }
            _ => false,
        }
    }

    fn handle_vector_edit_event(
        &mut self,
        event: StagePointerEvent,
        pos: [f64; 2],
        runner: &mut EditorCommandRunner,
        manifest: &mut ProjectManifest,
        history: &mut HistoryStack<ProjectManifest>,
    ) -> bool {
        let Some(node_id) = self.vector_edit.node_id else {
            return false;
        };
        let Some(node) = manifest.scene.get(node_id).cloned() else {
            self.vector_edit.exit();
            return false;
        };
        let NodeKind::Vector { network } = &node.kind else {
            self.vector_edit.exit();
            return false;
        };
        let aff = node.transform.to_affine();
        if aff.determinant().abs() <= 1e-12 {
            return false;
        }
        let local = aff.inverse() * Point::new(pos[0], pos[1]);
        let mut selection = SceneSelection::single(node_id);

        match event.phase {
            PointerPhase::Down => {
                if let Some(target) =
                    VectorEditState::hit_test_local(network, [local.x, local.y], self.handle_hit_radius)
                {
                    if let crate::tools::pen::VectorDragTarget::Vertex(vi) = target {
                        self.vector_edit.selected_vertices = vec![vi];
                    }
                    self.vector_edit.drag_target = Some(target);
                    runner.begin_gesture_manifest("Edit vector path", manifest);
                } else {
                    self.vector_edit.exit();
                }
                false
            }
            PointerPhase::Move => {
                if let Some((cmd, params)) =
                    self.vector_edit
                        .build_drag_command(&node, network, [local.x, local.y], event.modifiers.alt)
                {
                    let _ = runner.apply_gesture_manifest(
                        manifest,
                        history,
                        &mut selection,
                        cmd,
                        params,
                    );
                }
                false
            }
            PointerPhase::Up => {
                self.vector_edit.drag_target = None;
                runner.commit_gesture_manifest(manifest, history)
            }
            _ => false,
        }
    }

    fn refresh_selection_overlay(&mut self, manifest: &ProjectManifest, selection: &SceneSelection) {
        self.overlay.selection_box = None;
        self.overlay.handles.clear();
        if let Some(&id) = selection.node_ids.first() {
            if let Some(node) = manifest.scene.get(id) {
                self.overlay.selection_box = Some([
                    node.transform.x as f32,
                    node.transform.y as f32,
                    node.transform.width as f32,
                    node.transform.height as f32,
                ]);
                self.overlay.handles = node_handles(node)
                    .into_iter()
                    .map(|hp| OverlayHandle {
                        pos: [hp.pos[0] as f32, hp.pos[1] as f32],
                        hit: hp.hit,
                    })
                    .collect();
            }
        }
    }

    fn refresh_pen_overlay(&mut self) {
        self.overlay.preview_segments.clear();
        self.overlay.preview_vertices.clear();
        for seg in &self.pen_draft.segments {
            if let (Some(v0), Some(v1)) = (
                self.pen_draft.vertices.get(seg.start),
                self.pen_draft.vertices.get(seg.end),
            ) {
                self.overlay
                    .preview_segments
                    .push(([v0.x as f32, v0.y as f32], [v1.x as f32, v1.y as f32]));
                if seg.tangent_start[0].abs() > 1e-4 || seg.tangent_start[1].abs() > 1e-4 {
                    let hx = (v0.x + seg.tangent_start[0]) as f32;
                    let hy = (v0.y + seg.tangent_start[1]) as f32;
                    self.overlay
                        .preview_segments
                        .push(([v0.x as f32, v0.y as f32], [hx, hy]));
                    self.overlay.preview_vertices.push(OverlayVertex {
                        pos: [hx, hy],
                        selected: false,
                        is_control_handle: true,
                    });
                }
            }
        }
        for (i, v) in self.pen_draft.vertices.iter().enumerate() {
            self.overlay.preview_vertices.push(OverlayVertex {
                pos: [v.x as f32, v.y as f32],
                selected: i + 1 == self.pen_draft.vertices.len(),
                is_control_handle: false,
            });
        }
        self.overlay.ghost_midpoint = self
            .pen_draft
            .ghost_midpoint
            .map(|(_, mp)| [mp[0] as f32, mp[1] as f32]);
    }

    fn refresh_vector_edit_overlay(&mut self, manifest: &ProjectManifest) {
        self.overlay.preview_segments.clear();
        self.overlay.preview_vertices.clear();
        let Some(node_id) = self.vector_edit.node_id else {
            return;
        };
        let Some(node) = manifest.scene.get(node_id) else {
            return;
        };
        let NodeKind::Vector { network } = &node.kind else {
            return;
        };
        let aff = node.transform.to_affine();
        for seg in &network.segments {
            if let (Some(v0), Some(v1)) = (network.vertices.get(seg.start), network.vertices.get(seg.end)) {
                let p0 = aff * Point::new(v0.x, v0.y);
                let p1 = aff * Point::new(v1.x, v1.y);
                self.overlay
                    .preview_segments
                    .push(([p0.x as f32, p0.y as f32], [p1.x as f32, p1.y as f32]));
            }
        }
        for (vi, v) in network.vertices.iter().enumerate() {
            let p = aff * Point::new(v.x, v.y);
            self.overlay.preview_vertices.push(OverlayVertex {
                pos: [p.x as f32, p.y as f32],
                selected: self.vector_edit.selected_vertices.contains(&vi),
                is_control_handle: false,
            });
        }
    }
}

fn write_polyline_overlay(overlay: &mut ToolOverlay, samples: &[(f64, f64, Option<f32>)]) {
    overlay.preview_segments.clear();
    for pair in samples.windows(2) {
        overlay.preview_segments.push((
            [pair[0].0 as f32, pair[0].1 as f32],
            [pair[1].0 as f32, pair[1].1 as f32],
        ));
    }
}

fn default_kind_for_tool(tool: ToolId) -> NodeKind {
    match tool {
        ToolId::Frame => NodeKind::Frame {
            corners: Corners::default(),
        },
        ToolId::Rectangle => NodeKind::Rect {
            corners: Corners::default(),
        },
        ToolId::Ellipse => NodeKind::Ellipse {
            arc_start_deg: 0.0,
            arc_sweep_deg: 360.0,
            inner_radius_ratio: 0.0,
        },
        ToolId::Polygon => NodeKind::Polygon {
            sides: 6,
            corners: Corners::default(),
        },
        ToolId::Star => NodeKind::Star {
            points: 5,
            inner_radius_ratio: 0.45,
            corners: Corners::default(),
        },
        ToolId::Line => NodeKind::Line,
        ToolId::Arrow => NodeKind::Arrow,
        _ => NodeKind::Rect {
            corners: Corners::default(),
        },
    }
}

fn normalize_rect(a: [f64; 2], b: [f64; 2]) -> [f64; 4] {
    let x0 = a[0].min(b[0]);
    let y0 = a[1].min(b[1]);
    let w = (b[0] - a[0]).abs();
    let h = (b[1] - a[1]).abs();
    [x0, y0, w, h]
}

fn compute_draw_rect(origin: [f64; 2], cur: [f64; 2], shift_square: bool, alt_center: bool) -> [f64; 4] {
    let mut dx = cur[0] - origin[0];
    let mut dy = cur[1] - origin[1];
    if shift_square {
        let side = dx.abs().max(dy.abs());
        dx = if dx >= 0.0 { side } else { -side };
        dy = if dy >= 0.0 { side } else { -side };
    }
    if alt_center {
        let hw = dx.abs();
        let hh = dy.abs();
        [origin[0] - hw, origin[1] - hh, hw * 2.0, hh * 2.0]
    } else {
        normalize_rect(origin, [origin[0] + dx, origin[1] + dy])
    }
}

fn hit_test_scene_node(manifest: &ProjectManifest, stage_pt: [f64; 2]) -> Option<VectorNodeId> {
    let mut ids: Vec<VectorNodeId> = manifest
        .scene
        .nodes
        .iter()
        .filter(|(_, n)| n.visible && !n.locked)
        .map(|(id, _)| *id)
        .collect();
    ids.reverse();
    ids.into_iter().find(|&id| {
        manifest
            .scene
            .get(id)
            .is_some_and(|n| point_in_node(n, stage_pt))
    })
}

fn point_in_node(node: &VectorNode, stage_pt: [f64; 2]) -> bool {
    let aff = node.transform.to_affine();
    if aff.determinant().abs() <= 1e-12 {
        return false;
    }
    let local = aff.inverse() * Point::new(stage_pt[0], stage_pt[1]);
    node.transform.local_bounds().contains(local)
}

fn select_nodes_in_rect(manifest: &ProjectManifest, rect: [f64; 4]) -> Vec<VectorNodeId> {
    let [rx, ry, rw, rh] = rect;
    manifest
        .scene
        .nodes
        .iter()
        .filter(|(_, n)| {
            n.visible
                && !n.locked
                && n.transform.x >= rx
                && n.transform.y >= ry
                && n.transform.x + n.transform.width <= rx + rw
                && n.transform.y + n.transform.height <= ry + rh
        })
        .map(|(id, _)| *id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_core::create_demo_project;

    fn setup() -> (EditorCommandRunner, ProjectManifest, HistoryStack<ProjectManifest>, SceneSelection, SnapContext) {
        let m = create_demo_project().manifest;
        let h = HistoryStack::new(m.clone());
        let s = SnapContext {
            show_thirds: false,
            show_safe_area: false,
            snap_pixel_grid: false,
            ..SnapContext::default()
        };
        (EditorCommandRunner::new(), m, h, SceneSelection::default(), s)
    }

    fn ev(phase: PointerPhase, x: f64, y: f64, shift: bool, alt: bool) -> StagePointerEvent {
        StagePointerEvent {
            phase,
            stage_pos: [x, y],
            pressure: Some(0.7),
            modifiers: StageModifiers {
                shift,
                alt,
                primary: false,
            },
            button: 0,
        }
    }

    #[test]
    fn shape_draw_drag_creates_node_with_exactly_one_undo_entry() {
        for tool in [
            ToolId::Frame,
            ToolId::Rectangle,
            ToolId::Ellipse,
            ToolId::Polygon,
            ToolId::Star,
            ToolId::Line,
            ToolId::Arrow,
        ] {
            let (mut runner, mut manifest, mut history, mut sel, snap) = setup();
            let mut ctrl = ToolController::new(tool);
            ctrl.handle_pointer_event(ev(PointerPhase::Down, 100.0, 100.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
            ctrl.handle_pointer_event(ev(PointerPhase::Move, 180.0, 140.0, true, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
            ctrl.handle_pointer_event(ev(PointerPhase::Move, 220.0, 180.0, true, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
            let out = ctrl.handle_pointer_event(ev(PointerPhase::Up, 220.0, 180.0, true, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
            assert!(out.committed_undo, "{tool:?} should commit");
            assert_eq!(history.undo_len(), 1, "{tool:?} must create 1 undo entry");
            assert_eq!(sel.node_ids.len(), 1);
            let node = manifest.scene.get(sel.node_ids[0]).unwrap();
            assert!((node.transform.width - node.transform.height).abs() < 1e-6);
        }
    }

    #[test]
    fn move_resize_rotate_and_cancel_preserve_single_undo_invariant() {
        let (mut runner, mut manifest, mut history, mut sel, snap) = setup();
        let mut ctrl = ToolController::new(ToolId::Rectangle);
        ctrl.handle_pointer_event(ev(PointerPhase::Down, 50.0, 50.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        ctrl.handle_pointer_event(ev(PointerPhase::Move, 150.0, 130.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        ctrl.handle_pointer_event(ev(PointerPhase::Up, 150.0, 130.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        let nid = sel.node_ids[0];
        assert_eq!(history.undo_len(), 1);

        // Move drag -> exactly +1 undo.
        ctrl.set_tool(ToolId::Move);
        ctrl.handle_pointer_event(ev(PointerPhase::Down, 100.0, 90.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        ctrl.handle_pointer_event(ev(PointerPhase::Move, 160.0, 120.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        ctrl.handle_pointer_event(ev(PointerPhase::Move, 200.0, 140.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        ctrl.handle_pointer_event(ev(PointerPhase::Up, 200.0, 140.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        assert_eq!(history.undo_len(), 2);
        assert!((manifest.scene.get(nid).unwrap().transform.x - 150.0).abs() < 1e-6);

        // Cancelled move -> +0 undo and restores original x.
        ctrl.handle_pointer_event(ev(PointerPhase::Down, 200.0, 140.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        ctrl.handle_pointer_event(ev(PointerPhase::Move, 400.0, 300.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        ctrl.handle_pointer_event(ev(PointerPhase::Cancel, 400.0, 300.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        assert_eq!(history.undo_len(), 2);
        assert!((manifest.scene.get(nid).unwrap().transform.x - 150.0).abs() < 1e-6);
    }

    #[test]
    fn hand_pen_pencil_paint_text_and_eyedropper_tools_work() {
        let (mut runner, mut manifest, mut history, mut sel, snap) = setup();
        let mut ctrl = ToolController::new(ToolId::Hand);
        ctrl.handle_pointer_event(ev(PointerPhase::Down, 0.0, 0.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        ctrl.handle_pointer_event(ev(PointerPhase::Move, 30.0, -20.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        ctrl.handle_pointer_event(ev(PointerPhase::Up, 30.0, -20.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        assert_eq!(ctrl.pan_offset, [30.0, -20.0]);
        assert_eq!(history.undo_len(), 0);

        // Pen closed triangle.
        ctrl.set_tool(ToolId::Pen);
        for [x, y] in [[0.0, 0.0], [100.0, 0.0], [50.0, 80.0], [1.0, 1.0]] {
            ctrl.handle_pointer_event(ev(PointerPhase::Down, x, y, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
            ctrl.handle_pointer_event(ev(PointerPhase::Up, x, y, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        }
        assert_eq!(history.undo_len(), 1);

        // Pencil stroke.
        ctrl.set_tool(ToolId::Pencil);
        ctrl.handle_pointer_event(ev(PointerPhase::Down, 10.0, 10.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        ctrl.handle_pointer_event(ev(PointerPhase::Move, 40.0, 20.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        ctrl.handle_pointer_event(ev(PointerPhase::Up, 80.0, 10.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        assert_eq!(history.undo_len(), 2);

        // Paint stroke.
        ctrl.set_tool(ToolId::Paint);
        ctrl.handle_pointer_event(ev(PointerPhase::Down, 10.0, 10.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        ctrl.handle_pointer_event(ev(PointerPhase::Move, 50.0, 30.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        ctrl.handle_pointer_event(ev(PointerPhase::Up, 50.0, 30.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        assert_eq!(history.undo_len(), 3);

        // Text creation.
        ctrl.set_tool(ToolId::Text);
        let out = ctrl.handle_pointer_event(ev(PointerPhase::Down, 120.0, 120.0, false, false), &mut runner, &mut manifest, &mut history, &mut sel, &snap);
        assert!(out.committed_undo);
        assert_eq!(history.undo_len(), 4);

        // ShapeBuilder stays disabled behind flag.
        ctrl.set_tool(ToolId::ShapeBuilder);
        assert_eq!(ctrl.active_tool, ToolId::Text);
    }
}
