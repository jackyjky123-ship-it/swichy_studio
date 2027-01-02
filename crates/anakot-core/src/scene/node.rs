//! Project-level vector scene graph store (`SceneStore`), `VectorNode` model,
//! `NodeKind` (14 variants), structural sharing via `Arc<VectorNode>`, dirty
//! tracking, cycle-proof reparenting, and sanitization.

use crate::scene::layout_data::{AutoLayout, ChildLayout, Constraints, LayoutGrid};
use crate::scene::text_data::VectorTextData;
use anakot_vector::{
    sanitize_f32, Corners, Effect, NodeTransform, Paint, StrokeProps, VectorBlendMode,
    VectorNetwork,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use thiserror::Error;

fn default_true() -> bool {
    true
}

fn default_one_f32() -> f32 {
    1.0
}

fn default_next_id() -> u64 {
    1
}

/// Stable monotonic identifier for a node inside [`SceneStore`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct VectorNodeId(pub u64);

/// Alpha / outline / luminance mask interpretation for sibling mask layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskType {
    #[default]
    Alpha,
    Outline,
    Luminance,
}

/// Boolean constructive-solid-geometry operation applied across children of `BooleanOp`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BoolOpKind {
    #[default]
    Union,
    Subtract,
    Intersect,
    Exclude,
}

/// Legacy parametric primitive kinds preserved losslessly in v3 scenes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "shape", rename_all = "snake_case")]
pub enum ParametricShapeKind {
    Heart,
    Cross {
        #[serde(default, rename = "armThicknessPercent")]
        arm_thickness_percent: f64,
    },
    BlockArrow {
        #[serde(default, rename = "shaftWidthPercent")]
        shaft_width_percent: f64,
        #[serde(default, rename = "headLengthPercent")]
        head_length_percent: f64,
    },
    Diamond,
}

impl ParametricShapeKind {
    pub fn sanitize(&mut self) {
        match self {
            Self::Cross {
                arm_thickness_percent,
            } => {
                *arm_thickness_percent =
                    anakot_vector::sanitize_f64(*arm_thickness_percent, 33.0, 5.0, 95.0);
            }
            Self::BlockArrow {
                shaft_width_percent,
                head_length_percent,
            } => {
                *shaft_width_percent =
                    anakot_vector::sanitize_f64(*shaft_width_percent, 40.0, 5.0, 95.0);
                *head_length_percent =
                    anakot_vector::sanitize_f64(*head_length_percent, 40.0, 5.0, 95.0);
            }
            Self::Heart | Self::Diamond => {}
        }
    }
}

/// All 14 vector scene node variants.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum NodeKind {
    Frame {
        #[serde(default)]
        corners: Corners,
    },
    Group,
    Section,
    Rect {
        #[serde(default)]
        corners: Corners,
    },
    Ellipse {
        #[serde(default, rename = "arcStartDeg")]
        arc_start_deg: f64,
        #[serde(default = "default_360", rename = "arcSweepDeg")]
        arc_sweep_deg: f64,
        #[serde(default, rename = "innerRadiusRatio")]
        inner_radius_ratio: f64,
    },
    Polygon {
        #[serde(default = "default_polygon_sides")]
        sides: u32,
        #[serde(default)]
        corners: Corners,
    },
    Star {
        #[serde(default = "default_star_points")]
        points: u32,
        #[serde(default = "default_star_inner_ratio", rename = "innerRadiusRatio")]
        inner_radius_ratio: f64,
        #[serde(default)]
        corners: Corners,
    },
    Line,
    Arrow,
    ParametricShape {
        #[serde(rename = "parametric")]
        kind: ParametricShapeKind,
        #[serde(default)]
        corners: Corners,
    },
    Vector {
        #[serde(default)]
        network: VectorNetwork,
    },
    Text {
        #[serde(default)]
        data: VectorTextData,
    },
    BooleanOp {
        #[serde(default)]
        op: BoolOpKind,
    },
    Slice,
}

fn default_360() -> f64 {
    360.0
}

fn default_polygon_sides() -> u32 {
    6
}

fn default_star_points() -> u32 {
    5
}

fn default_star_inner_ratio() -> f64 {
    0.45
}

impl NodeKind {
    pub fn sanitize(&mut self) {
        match self {
            Self::Frame { corners } | Self::Rect { corners } => corners.sanitize(),
            Self::Ellipse {
                arc_start_deg,
                arc_sweep_deg,
                inner_radius_ratio,
            } => {
                *arc_start_deg =
                    anakot_vector::sanitize_f64(*arc_start_deg, 0.0, -36_000.0, 36_000.0) % 360.0;
                *arc_sweep_deg =
                    anakot_vector::sanitize_f64(*arc_sweep_deg, 360.0, 0.0, 360.0);
                *inner_radius_ratio =
                    anakot_vector::sanitize_f64(*inner_radius_ratio, 0.0, 0.0, 0.99);
            }
            Self::Polygon { sides, corners } => {
                *sides = (*sides).clamp(3, 128);
                corners.sanitize();
            }
            Self::Star {
                points,
                inner_radius_ratio,
                corners,
            } => {
                *points = (*points).clamp(3, 128);
                *inner_radius_ratio =
                    anakot_vector::sanitize_f64(*inner_radius_ratio, 0.45, 0.01, 0.99);
                corners.sanitize();
            }
            Self::ParametricShape { kind, corners } => {
                kind.sanitize();
                corners.sanitize();
            }
            Self::Vector { network } => network.sanitize(),
            Self::Text { data } => data.sanitize(),
            Self::Group | Self::Section | Self::Line | Self::Arrow | Self::BooleanOp { .. } | Self::Slice => {}
        }
    }

    pub fn default_name(&self) -> &'static str {
        match self {
            Self::Frame { .. } => "Frame",
            Self::Group => "Group",
            Self::Section => "Section",
            Self::Rect { .. } => "Rectangle",
            Self::Ellipse { .. } => "Ellipse",
            Self::Polygon { .. } => "Polygon",
            Self::Star { .. } => "Star",
            Self::Line => "Line",
            Self::Arrow => "Arrow",
            Self::ParametricShape { .. } => "Shape",
            Self::Vector { .. } => "Vector",
            Self::Text { .. } => "Text",
            Self::BooleanOp { .. } => "Boolean",
            Self::Slice => "Slice",
        }
    }

    pub fn is_container(&self) -> bool {
        matches!(
            self,
            Self::Frame { .. } | Self::Group | Self::Section | Self::BooleanOp { .. }
        )
    }
}

/// Complete persistent vector scene node stored inside `SceneStore`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VectorNode {
    pub id: VectorNodeId,
    pub name: String,
    pub kind: NodeKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<VectorNodeId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<VectorNodeId>,
    #[serde(default)]
    pub transform: NodeTransform,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default = "default_one_f32")]
    pub opacity: f32,
    #[serde(default)]
    pub blend: VectorBlendMode,
    #[serde(default)]
    pub clip_content: bool,
    #[serde(default)]
    pub is_mask: bool,
    #[serde(default)]
    pub mask_type: MaskType,
    #[serde(default)]
    pub show_mask: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fills: Vec<Paint>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strokes: Vec<Paint>,
    #[serde(default)]
    pub stroke: StrokeProps,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_layout: Option<AutoLayout>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_layout: Option<ChildLayout>,
    #[serde(default)]
    pub constraints: Constraints,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layout_grids: Vec<LayoutGrid>,
    /// True when this node (or a visible descendant) has `BackgroundBlur` or `Glass`.
    #[serde(default)]
    pub needs_stage_underlay: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, String>,
}

impl VectorNode {
    pub fn new(id: VectorNodeId, name: impl Into<String>, kind: NodeKind) -> Self {
        let mut node = Self {
            id,
            name: name.into(),
            kind,
            parent: None,
            children: Vec::new(),
            transform: NodeTransform::default(),
            visible: true,
            locked: false,
            opacity: 1.0,
            blend: VectorBlendMode::PassThrough,
            clip_content: false,
            is_mask: false,
            mask_type: MaskType::Alpha,
            show_mask: false,
            fills: Vec::new(),
            strokes: Vec::new(),
            stroke: StrokeProps::default(),
            effects: Vec::new(),
            auto_layout: None,
            child_layout: None,
            constraints: Constraints::default(),
            layout_grids: Vec::new(),
            needs_stage_underlay: false,
            metadata: BTreeMap::new(),
        };
        node.sanitize();
        node
    }

    pub fn sanitize(&mut self) {
        self.kind.sanitize();
        self.transform.sanitize();
        self.opacity = sanitize_f32(self.opacity, 1.0, 0.0, 1.0);
        for fill in &mut self.fills {
            fill.sanitize();
        }
        for stroke in &mut self.strokes {
            stroke.sanitize();
        }
        self.stroke.sanitize();
        for effect in &mut self.effects {
            effect.sanitize();
        }
        if let Some(layout) = &mut self.auto_layout {
            layout.sanitize();
        }
        if let Some(cl) = &mut self.child_layout {
            cl.sanitize();
        }
        for grid in &mut self.layout_grids {
            grid.sanitize();
        }
        self.refresh_underlay_flag();
    }

    /// Recompute `needs_stage_underlay` from this node's own visible effects.
    pub fn refresh_underlay_flag(&mut self) {
        self.needs_stage_underlay =
            self.visible && self.effects.iter().any(Effect::requires_underlay);
    }
}

/// Bitflag summary describing what changed on a dirty node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DirtyFlags(pub u8);

impl DirtyFlags {
    pub const NONE: Self = Self(0);
    pub const GEOMETRY: Self = Self(1 << 0);
    pub const PAINT: Self = Self(1 << 1);
    pub const LAYOUT: Self = Self(1 << 2);
    pub const HIERARCHY: Self = Self(1 << 3);
    pub const ALL: Self = Self(0x0f);

    pub fn insert(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Transient per-node invalidation set skipped during serialization and equality.
#[derive(Debug, Clone, Default)]
pub struct DirtySet {
    nodes: BTreeMap<VectorNodeId, DirtyFlags>,
    generation: u64,
}

impl DirtySet {
    pub fn mark(&mut self, id: VectorNodeId, flags: DirtyFlags) {
        self.nodes.entry(id).or_default().insert(flags);
        self.generation = self.generation.wrapping_add(1);
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn nodes(&self) -> &BTreeMap<VectorNodeId, DirtyFlags> {
        &self.nodes
    }

    pub fn take(&mut self) -> BTreeMap<VectorNodeId, DirtyFlags> {
        std::mem::take(&mut self.nodes)
    }
}

/// Errors returned by [`SceneStore`] hierarchy operations.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SceneError {
    #[error("vector node {0:?} not found")]
    NodeNotFound(VectorNodeId),
    #[error("parent vector node {0:?} not found")]
    ParentNotFound(VectorNodeId),
    #[error("reparenting {child:?} under {parent:?} would create a cycle")]
    CycleDetected {
        child: VectorNodeId,
        parent: VectorNodeId,
    },
    #[error("invalid child index {index} (len {len})")]
    InvalidIndex { index: usize, len: usize },
}

/// Project-level scene graph backed by `Arc<VectorNode>` for cheap undo snapshots.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneStore {
    #[serde(default, with = "arc_node_map_serde")]
    pub nodes: BTreeMap<VectorNodeId, Arc<VectorNode>>,
    #[serde(default = "default_next_id")]
    pub next_id: u64,
    #[serde(skip)]
    dirty: DirtySet,
}

mod arc_node_map_serde {
    use super::{VectorNode, VectorNodeId};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    pub fn serialize<S: Serializer>(
        map: &BTreeMap<VectorNodeId, Arc<VectorNode>>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let borrowed: BTreeMap<&VectorNodeId, &VectorNode> =
            map.iter().map(|(k, v)| (k, v.as_ref())).collect();
        borrowed.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<VectorNodeId, Arc<VectorNode>>, D::Error> {
        let owned = BTreeMap::<VectorNodeId, VectorNode>::deserialize(deserializer)?;
        Ok(owned.into_iter().map(|(k, v)| (k, Arc::new(v))).collect())
    }
}

impl Default for SceneStore {
    fn default() -> Self {
        Self {
            nodes: BTreeMap::new(),
            next_id: 1,
            dirty: DirtySet::default(),
        }
    }
}

// Transient dirty tracking must not affect manifest equality / round-trip checks.
impl PartialEq for SceneStore {
    fn eq(&self, other: &Self) -> bool {
        self.nodes == other.nodes && self.next_id == other.next_id
    }
}

impl SceneStore {
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn alloc_id(&mut self) -> VectorNodeId {
        let id = VectorNodeId(self.next_id.max(1));
        self.next_id = id.0.saturating_add(1);
        id
    }

    pub fn contains(&self, id: VectorNodeId) -> bool {
        self.nodes.contains_key(&id)
    }

    pub fn get(&self, id: VectorNodeId) -> Option<&VectorNode> {
        self.nodes.get(&id).map(Arc::as_ref)
    }

    /// Mutable access using `Arc::make_mut` so untouched history snapshots share memory.
    pub fn get_mut(&mut self, id: VectorNodeId) -> Option<&mut VectorNode> {
        let arc = self.nodes.get_mut(&id)?;
        self.dirty.mark(id, DirtyFlags::ALL);
        Some(Arc::make_mut(arc))
    }

    pub fn insert_root(&mut self, mut node: VectorNode) -> VectorNodeId {
        if node.id.0 == 0 {
            node.id = self.alloc_id();
        } else if node.id.0 >= self.next_id {
            self.next_id = node.id.0.saturating_add(1);
        }
        node.parent = None;
        node.sanitize();
        let id = node.id;
        self.nodes.insert(id, Arc::new(node));
        self.dirty.mark(id, DirtyFlags::ALL);
        id
    }

    pub fn insert_child(
        &mut self,
        parent_id: VectorNodeId,
        mut node: VectorNode,
        index: Option<usize>,
    ) -> Result<VectorNodeId, SceneError> {
        if !self.nodes.contains_key(&parent_id) {
            return Err(SceneError::ParentNotFound(parent_id));
        }
        if node.id.0 == 0 {
            node.id = self.alloc_id();
        } else if node.id.0 >= self.next_id {
            self.next_id = node.id.0.saturating_add(1);
        }
        node.parent = Some(parent_id);
        node.sanitize();
        let id = node.id;
        self.nodes.insert(id, Arc::new(node));

        if let Some(parent) = self.nodes.get_mut(&parent_id) {
            let parent = Arc::make_mut(parent);
            let insert_at = index.unwrap_or(parent.children.len()).min(parent.children.len());
            parent.children.insert(insert_at, id);
        }
        self.dirty.mark(id, DirtyFlags::ALL);
        self.dirty.mark(parent_id, DirtyFlags::HIERARCHY);
        Ok(id)
    }

    /// True if `potential_ancestor` is equal to `node_id` or lies above it in the parent chain.
    pub fn is_ancestor(&self, potential_ancestor: VectorNodeId, node_id: VectorNodeId) -> bool {
        let mut cursor = Some(node_id);
        let mut guard = 0usize;
        while let Some(id) = cursor {
            if id == potential_ancestor {
                return true;
            }
            guard += 1;
            if guard > self.nodes.len() + 1 {
                break;
            }
            cursor = self.nodes.get(&id).and_then(|n| n.parent);
        }
        false
    }

    /// Return `root_id` followed by all descendants in depth-first pre-order.
    pub fn subtree_ids(&self, root_id: VectorNodeId) -> Vec<VectorNodeId> {
        let mut out = Vec::new();
        let mut visited = HashSet::new();
        let mut stack = vec![root_id];
        while let Some(id) = stack.pop() {
            if !visited.insert(id) {
                continue;
            }
            if let Some(node) = self.nodes.get(&id) {
                out.push(id);
                for &child in node.children.iter().rev() {
                    stack.push(child);
                }
            }
        }
        out
    }

    /// Remove `root_id` and its entire subtree, detaching from its parent if any.
    pub fn remove_subtree(&mut self, root_id: VectorNodeId) -> Result<Vec<VectorNodeId>, SceneError> {
        let parent_id = self
            .nodes
            .get(&root_id)
            .ok_or(SceneError::NodeNotFound(root_id))?
            .parent;
        if let Some(pid) = parent_id {
            if let Some(parent) = self.nodes.get_mut(&pid) {
                Arc::make_mut(parent).children.retain(|&c| c != root_id);
                self.dirty.mark(pid, DirtyFlags::HIERARCHY);
            }
        }
        let ids = self.subtree_ids(root_id);
        for &id in &ids {
            self.nodes.remove(&id);
            self.dirty.mark(id, DirtyFlags::HIERARCHY);
        }
        Ok(ids)
    }

    /// Move `child_id` under `new_parent_id` (or root if `None`), rejecting cycles.
    pub fn reparent(
        &mut self,
        child_id: VectorNodeId,
        new_parent_id: Option<VectorNodeId>,
        index: Option<usize>,
    ) -> Result<(), SceneError> {
        if !self.nodes.contains_key(&child_id) {
            return Err(SceneError::NodeNotFound(child_id));
        }
        if let Some(pid) = new_parent_id {
            if !self.nodes.contains_key(&pid) {
                return Err(SceneError::ParentNotFound(pid));
            }
            if self.is_ancestor(child_id, pid) {
                return Err(SceneError::CycleDetected {
                    child: child_id,
                    parent: pid,
                });
            }
        }

        let old_parent = self.nodes.get(&child_id).and_then(|n| n.parent);
        if let Some(old_pid) = old_parent {
            if let Some(old_p) = self.nodes.get_mut(&old_pid) {
                Arc::make_mut(old_p).children.retain(|&c| c != child_id);
                self.dirty.mark(old_pid, DirtyFlags::HIERARCHY);
            }
        }

        if let Some(node) = self.nodes.get_mut(&child_id) {
            Arc::make_mut(node).parent = new_parent_id;
            self.dirty.mark(child_id, DirtyFlags::HIERARCHY);
        }

        if let Some(new_pid) = new_parent_id {
            if let Some(new_p) = self.nodes.get_mut(&new_pid) {
                let p = Arc::make_mut(new_p);
                let pos = index.unwrap_or(p.children.len()).min(p.children.len());
                p.children.insert(pos, child_id);
                self.dirty.mark(new_pid, DirtyFlags::HIERARCHY);
            }
        }
        Ok(())
    }

    /// Reorder `child_id` within its current parent's child list to `new_index`.
    pub fn reorder(&mut self, child_id: VectorNodeId, new_index: usize) -> Result<(), SceneError> {
        let parent_id = self
            .nodes
            .get(&child_id)
            .ok_or(SceneError::NodeNotFound(child_id))?
            .parent;
        let Some(pid) = parent_id else {
            return Ok(());
        };
        let parent = self
            .nodes
            .get_mut(&pid)
            .ok_or(SceneError::ParentNotFound(pid))?;
        let parent = Arc::make_mut(parent);
        let Some(cur) = parent.children.iter().position(|&c| c == child_id) else {
            return Err(SceneError::NodeNotFound(child_id));
        };
        let target = new_index.min(parent.children.len().saturating_sub(1));
        let moved = parent.children.remove(cur);
        parent.children.insert(target, moved);
        self.dirty.mark(pid, DirtyFlags::HIERARCHY);
        Ok(())
    }

    /// Deep-clone `root_id` and its descendants with fresh IDs, attaching next to `root_id`.
    pub fn duplicate_subtree(&mut self, root_id: VectorNodeId) -> Result<VectorNodeId, SceneError> {
        let source_ids = self.subtree_ids(root_id);
        if source_ids.is_empty() {
            return Err(SceneError::NodeNotFound(root_id));
        }

        let mut id_map = BTreeMap::new();
        for &old_id in &source_ids {
            id_map.insert(old_id, self.alloc_id());
        }

        let root_parent = self.nodes.get(&root_id).and_then(|n| n.parent);
        for &old_id in &source_ids {
            let mut cloned = self
                .nodes
                .get(&old_id)
                .ok_or(SceneError::NodeNotFound(old_id))?
                .as_ref()
                .clone();
            let new_id = id_map[&old_id];
            cloned.id = new_id;
            cloned.parent = if old_id == root_id {
                root_parent
            } else {
                cloned.parent.and_then(|p| id_map.get(&p).copied())
            };
            cloned.children = cloned
                .children
                .into_iter()
                .filter_map(|c| id_map.get(&c).copied())
                .collect();
            self.nodes.insert(new_id, Arc::new(cloned));
            self.dirty.mark(new_id, DirtyFlags::ALL);
        }

        let new_root = id_map[&root_id];
        if let Some(pid) = root_parent {
            if let Some(parent) = self.nodes.get_mut(&pid) {
                let p = Arc::make_mut(parent);
                let insert_at = p
                    .children
                    .iter()
                    .position(|&c| c == root_id)
                    .map(|idx| idx + 1)
                    .unwrap_or(p.children.len());
                p.children.insert(insert_at, new_root);
                self.dirty.mark(pid, DirtyFlags::HIERARCHY);
            }
        }
        Ok(new_root)
    }

    pub fn mark_dirty(&mut self, id: VectorNodeId, flags: DirtyFlags) {
        self.dirty.mark(id, flags);
    }

    pub fn dirty(&self) -> &DirtySet {
        &self.dirty
    }

    pub fn take_dirty(&mut self) -> BTreeMap<VectorNodeId, DirtyFlags> {
        self.dirty.take()
    }

    /// Repair `next_id`, sanitize all nodes, prune dangling/duplicate edges, and break cycles.
    pub fn sanitize(&mut self) {
        let max_id = self.nodes.keys().map(|id| id.0).max().unwrap_or(0);
        if self.next_id <= max_id {
            self.next_id = max_id.saturating_add(1);
        }
        if self.next_id == 0 {
            self.next_id = 1;
        }

        let valid_ids: HashSet<VectorNodeId> = self.nodes.keys().copied().collect();
        let mut updates: Vec<(VectorNodeId, VectorNode)> = Vec::new();
        for (&id, arc) in &self.nodes {
            let mut node = arc.as_ref().clone();
            node.id = id;
            if let Some(pid) = node.parent {
                if !valid_ids.contains(&pid) || pid == id {
                    node.parent = None;
                }
            }
            let mut seen_children = HashSet::new();
            node.children
                .retain(|c| valid_ids.contains(c) && *c != id && seen_children.insert(*c));
            node.sanitize();
            if &node != arc.as_ref() {
                updates.push((id, node));
            }
        }
        for (id, node) in updates {
            self.nodes.insert(id, Arc::new(node));
        }

        // Break any remaining parent cycles deterministically in ascending ID order.
        let ids: Vec<VectorNodeId> = self.nodes.keys().copied().collect();
        let mut break_ids = Vec::new();
        for id in ids {
            let mut seen = HashSet::new();
            seen.insert(id);
            let mut cur = self.nodes.get(&id).and_then(|n| n.parent);
            while let Some(pid) = cur {
                if !seen.insert(pid) {
                    break_ids.push(id);
                    break;
                }
                cur = self.nodes.get(&pid).and_then(|n| n.parent);
            }
        }
        for id in break_ids {
            let old_p = self.nodes.get(&id).and_then(|n| n.parent);
            if let Some(node) = self.nodes.get_mut(&id) {
                Arc::make_mut(node).parent = None;
            }
            if let Some(pid) = old_p {
                if let Some(parent) = self.nodes.get_mut(&pid) {
                    Arc::make_mut(parent).children.retain(|&c| c != id);
                }
            }
        }

        // Propagate child `needs_stage_underlay` upward so root clips stay accurate.
        let all_ids: Vec<VectorNodeId> = self.nodes.keys().copied().collect();
        let mut underlay_roots = HashSet::new();
        for id in all_ids {
            if self
                .nodes
                .get(&id)
                .map(|n| n.visible && n.effects.iter().any(Effect::requires_underlay))
                .unwrap_or(false)
            {
                let mut cur = Some(id);
                let mut guard = 0usize;
                while let Some(node_id) = cur {
                    underlay_roots.insert(node_id);
                    guard += 1;
                    if guard > self.nodes.len() + 1 {
                        break;
                    }
                    cur = self.nodes.get(&node_id).and_then(|n| n.parent);
                }
            }
        }
        for id in underlay_roots {
            if let Some(node) = self.nodes.get_mut(&id) {
                if !node.needs_stage_underlay {
                    Arc::make_mut(node).needs_stage_underlay = true;
                }
            }
        }
    }
}
