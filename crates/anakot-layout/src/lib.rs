//! Pure Figma-semantics auto-layout, resize constraints, and visual layout grid engine.

pub mod constraints;
pub mod flow;
pub mod grid;
pub mod grids;

pub use constraints::{
    apply_axis_constraint, apply_constraints, apply_constraints_with_limits,
    resize_with_constraints, scale_group_proportional,
};
pub use grid::{compute_grid_geometry, GridCellPlacement, GridGeometry, GridTrackRect};
pub use grids::{grid_snap_lines, layout_grid_geometry, GridBandRect, GridSnapLines, LayoutGridGeometry};

use anakot_core::{LayoutRunOutcome, SceneLayoutRunner, SceneStore, SceneTextMeasure, VectorNodeId};
use flow::{solve_node, SolveCtx};
use std::collections::HashSet;

/// Auto-layout solver implementing Figma-style semantics without external layout engines.
#[derive(Debug, Default, Clone, Copy)]
pub struct LayoutEngine;

impl LayoutEngine {
    pub fn new() -> Self {
        Self
    }
}

impl SceneLayoutRunner for LayoutEngine {
    fn run_layout(
        &self,
        scene: &mut SceneStore,
        root_id: VectorNodeId,
        text_measure: &dyn SceneTextMeasure,
    ) -> LayoutRunOutcome {
        if !scene.contains(root_id) {
            return LayoutRunOutcome::default();
        }
        let mut updated = Vec::new();
        let mut seen = HashSet::new();
        let mut stack = Vec::new();
        let mut ctx = SolveCtx {
            scene,
            text_measure,
            updated: &mut updated,
            seen: &mut seen,
            stack: &mut stack,
        };
        let _ = solve_node(&mut ctx, root_id, None, None);
        LayoutRunOutcome {
            updated_nodes: updated,
        }
    }
}
