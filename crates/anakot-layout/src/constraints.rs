//! Resize constraints (`Min`, `Max`, `MinMax`, `Center`, `Scale`) and
//! proportional group scaling.

use anakot_core::{
    ChildLayout, ConstraintAxis, Constraints, DirtyFlags, LayoutMode, LayoutRunOutcome, NodeKind,
    SceneStore, VectorNodeId,
};
use anakot_vector::{sanitize_coord, sanitize_dim, NodeTransform};
use std::collections::HashSet;
use std::sync::Arc;

const EPS: f64 = 1e-6;
const MAX_DEPTH: usize = 64;

/// Compute the new `(position, size)` on a single axis after resizing a parent
/// from `old_parent_size` to `new_parent_size` under `axis`.
pub fn apply_axis_constraint(
    pos: f64,
    size: f64,
    old_parent_size: f64,
    new_parent_size: f64,
    axis: ConstraintAxis,
) -> (f64, f64) {
    let p = sanitize_coord(pos);
    let s = sanitize_dim(size);
    let old_p = sanitize_dim(old_parent_size);
    let new_p = sanitize_dim(new_parent_size);
    let delta = new_p - old_p;

    let (new_pos, new_size) = match axis {
        ConstraintAxis::Min => (p, s),
        ConstraintAxis::Max => (p + delta, s),
        ConstraintAxis::MinMax => (p, (s + delta).max(0.0)),
        ConstraintAxis::Center => (p + delta * 0.5, s),
        ConstraintAxis::Scale => {
            if old_p > 1e-9 {
                let ratio = new_p / old_p;
                (p * ratio, s * ratio)
            } else {
                (p, s)
            }
        }
    };

    (sanitize_coord(new_pos), sanitize_dim(new_size))
}

/// Apply horizontal and vertical resize constraints to a child [`NodeTransform`].
pub fn apply_constraints(
    transform: &NodeTransform,
    old_parent_size: (f64, f64),
    new_parent_size: (f64, f64),
    constraints: Constraints,
) -> NodeTransform {
    let (x, width) = apply_axis_constraint(
        transform.x,
        transform.width,
        old_parent_size.0,
        new_parent_size.0,
        constraints.horizontal,
    );
    let (y, height) = apply_axis_constraint(
        transform.y,
        transform.height,
        old_parent_size.1,
        new_parent_size.1,
        constraints.vertical,
    );

    let mut out = *transform;
    out.x = x;
    out.y = y;
    out.width = width;
    out.height = height;
    out.sanitize();
    out
}

/// Apply resize constraints and then clamp the resulting width/height to optional
/// [`ChildLayout`] min/max bounds.
pub fn apply_constraints_with_limits(
    transform: &NodeTransform,
    old_parent_size: (f64, f64),
    new_parent_size: (f64, f64),
    constraints: Constraints,
    child_layout: Option<&ChildLayout>,
) -> NodeTransform {
    let mut out = apply_constraints(transform, old_parent_size, new_parent_size, constraints);
    if let Some(cl) = child_layout {
        out.width = clamp_dim_opt(out.width, cl.min_width, cl.max_width);
        out.height = clamp_dim_opt(out.height, cl.min_height, cl.max_height);
    }
    out.sanitize();
    out
}

pub(crate) fn clamp_dim_opt(val: f64, min_v: Option<f64>, max_v: Option<f64>) -> f64 {
    let mut v = sanitize_dim(val);
    if let Some(min_bound) = min_v {
        v = v.max(sanitize_dim(min_bound));
    }
    if let Some(max_bound) = max_v {
        let cap = match min_v {
            Some(min_bound) => sanitize_dim(max_bound).max(sanitize_dim(min_bound)),
            None => sanitize_dim(max_bound),
        };
        v = v.min(cap);
    }
    v
}

pub(crate) fn transform_changed(a: &NodeTransform, b: &NodeTransform) -> bool {
    (a.x - b.x).abs() > EPS
        || (a.y - b.y).abs() > EPS
        || (a.width - b.width).abs() > EPS
        || (a.height - b.height).abs() > EPS
}

pub(crate) fn write_transform(
    scene: &mut SceneStore,
    id: VectorNodeId,
    next: NodeTransform,
    updated: &mut Vec<VectorNodeId>,
    seen_updated: &mut HashSet<VectorNodeId>,
) -> bool {
    let mut clean = next;
    clean.sanitize();
    let changed = match scene.get(id) {
        Some(node) => transform_changed(&node.transform, &clean),
        None => return false,
    };
    if !changed {
        return false;
    }
    if let Some(arc) = scene.nodes.get_mut(&id) {
        Arc::make_mut(arc).transform = clean;
        let mut flags = DirtyFlags::LAYOUT;
        flags.insert(DirtyFlags::GEOMETRY);
        scene.mark_dirty(id, flags);
        if seen_updated.insert(id) {
            updated.push(id);
        }
        true
    } else {
        false
    }
}

pub(crate) struct ConstraintWalk<'a> {
    pub updated: &'a mut Vec<VectorNodeId>,
    pub seen: &'a mut HashSet<VectorNodeId>,
    pub stack: &'a mut Vec<VectorNodeId>,
}

/// Apply parent resize constraints to direct children (or scale proportionally for `Group`).
///
/// For auto-layout containers, only children marked `absolute` receive constraint updates.
pub(crate) fn apply_constraints_to_children(
    scene: &mut SceneStore,
    parent_id: VectorNodeId,
    old_size: (f64, f64),
    new_size: (f64, f64),
    only_absolute: bool,
    walk: &mut ConstraintWalk<'_>,
) {
    if walk.stack.len() >= MAX_DEPTH {
        return;
    }
    let old_w = sanitize_dim(old_size.0);
    let old_h = sanitize_dim(old_size.1);
    let new_w = sanitize_dim(new_size.0);
    let new_h = sanitize_dim(new_size.1);
    if (new_w - old_w).abs() <= EPS && (new_h - old_h).abs() <= EPS {
        return;
    }

    let Some(parent) = scene.get(parent_id) else {
        return;
    };
    let is_group = matches!(parent.kind, NodeKind::Group);
    let children = parent.children.clone();

    for child_id in children {
        if walk.stack.contains(&child_id) {
            continue;
        }
        let Some(child) = scene.get(child_id) else {
            continue;
        };
        let is_absolute = child.child_layout.as_ref().is_some_and(|cl| cl.absolute);
        if only_absolute && !is_absolute {
            continue;
        }
        let old_child = child.transform;
        let constraints = if is_group {
            Constraints {
                horizontal: ConstraintAxis::Scale,
                vertical: ConstraintAxis::Scale,
            }
        } else {
            child.constraints
        };
        let cl = child.child_layout.clone();
        let next_child = if is_group {
            apply_constraints(&old_child, (old_w, old_h), (new_w, new_h), constraints)
        } else {
            apply_constraints_with_limits(
                &old_child,
                (old_w, old_h),
                (new_w, new_h),
                constraints,
                cl.as_ref(),
            )
        };
        let has_auto_layout = child
            .auto_layout
            .as_ref()
            .is_some_and(|al| al.mode != LayoutMode::None);
        write_transform(scene, child_id, next_child, walk.updated, walk.seen);

        let child_resized = (next_child.width - old_child.width).abs() > EPS
            || (next_child.height - old_child.height).abs() > EPS;
        if child_resized && (is_group || !has_auto_layout) {
            walk.stack.push(child_id);
            apply_constraints_to_children(
                scene,
                child_id,
                (old_child.width, old_child.height),
                (next_child.width, next_child.height),
                has_auto_layout,
                walk,
            );
            walk.stack.pop();
        }
    }
}

/// Resize a frame/section/group to `(new_width, new_height)` and update its
/// descendants according to their resize constraints (or proportional scaling
/// for `NodeKind::Group`).
pub fn resize_with_constraints(
    scene: &mut SceneStore,
    frame_id: VectorNodeId,
    new_width: f64,
    new_height: f64,
) -> LayoutRunOutcome {
    let Some(node) = scene.get(frame_id) else {
        return LayoutRunOutcome::default();
    };
    let old_t = node.transform;
    let is_group = matches!(node.kind, NodeKind::Group);
    let has_auto_layout = node
        .auto_layout
        .as_ref()
        .is_some_and(|al| al.mode != LayoutMode::None);
    let mut next_t = old_t;
    next_t.width = sanitize_dim(new_width);
    next_t.height = sanitize_dim(new_height);

    let mut updated = Vec::new();
    let mut seen = HashSet::new();
    write_transform(scene, frame_id, next_t, &mut updated, &mut seen);

    let mut stack = vec![frame_id];
    let mut walk = ConstraintWalk {
        updated: &mut updated,
        seen: &mut seen,
        stack: &mut stack,
    };
    apply_constraints_to_children(
        scene,
        frame_id,
        (old_t.width, old_t.height),
        (next_t.width, next_t.height),
        !is_group && has_auto_layout,
        &mut walk,
    );

    LayoutRunOutcome {
        updated_nodes: updated,
    }
}

/// Scale a `Group` (or any container) and all of its descendants proportionally
/// to `(new_width, new_height)`.
pub fn scale_group_proportional(
    scene: &mut SceneStore,
    group_id: VectorNodeId,
    new_width: f64,
    new_height: f64,
) -> LayoutRunOutcome {
    let Some(node) = scene.get(group_id) else {
        return LayoutRunOutcome::default();
    };
    let old_t = node.transform;
    let target_w = sanitize_dim(new_width);
    let target_h = sanitize_dim(new_height);
    let sx = if old_t.width > 1e-9 {
        target_w / old_t.width
    } else {
        1.0
    };
    let sy = if old_t.height > 1e-9 {
        target_h / old_t.height
    } else {
        1.0
    };

    let mut next_t = old_t;
    next_t.width = target_w;
    next_t.height = target_h;

    let mut updated = Vec::new();
    let mut seen = HashSet::new();
    write_transform(scene, group_id, next_t, &mut updated, &mut seen);

    let mut stack = vec![group_id];
    scale_descendants(scene, group_id, sx, sy, &mut updated, &mut seen, &mut stack);

    LayoutRunOutcome {
        updated_nodes: updated,
    }
}

fn scale_descendants(
    scene: &mut SceneStore,
    parent_id: VectorNodeId,
    sx: f64,
    sy: f64,
    updated: &mut Vec<VectorNodeId>,
    seen: &mut HashSet<VectorNodeId>,
    stack: &mut Vec<VectorNodeId>,
) {
    if stack.len() >= MAX_DEPTH {
        return;
    }
    let Some(parent) = scene.get(parent_id) else {
        return;
    };
    let children = parent.children.clone();
    for child_id in children {
        if stack.contains(&child_id) {
            continue;
        }
        let Some(child) = scene.get(child_id) else {
            continue;
        };
        let mut next = child.transform;
        next.x = sanitize_coord(next.x * sx);
        next.y = sanitize_coord(next.y * sy);
        next.width = sanitize_dim(next.width * sx);
        next.height = sanitize_dim(next.height * sy);
        write_transform(scene, child_id, next, updated, seen);

        stack.push(child_id);
        scale_descendants(scene, child_id, sx, sy, updated, seen, stack);
        stack.pop();
    }
}
