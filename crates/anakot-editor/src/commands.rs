//! Editor command runner bridging `anakot-core::commands::dispatch_command`
//! with `EditorState`, `HistoryStack`, `TextEngine`, and `LayoutEngine`.
//!
//! Enforces **single-undo gesture transactions**: multi-frame drags/scrubs call
//! `begin_gesture` -> `apply_gesture_command`* -> `commit_gesture`, producing
//! **exactly one** undo snapshot on commit and **zero** on cancel or no-op.

use crate::state::EditorState;
use anakot_core::{
    dispatch_command, list_commands, normalize_manifest, CommandCategory, CommandError,
    CommandOutcome, CommandServices, CommandSpec, HistoryStack, ProjectManifest, SceneSelection,
};
use anakot_layout::LayoutEngine;
use anakot_text::TextEngine;
use anakot_ui::{KeyAction, Modifiers};
use serde_json::Value;

/// In-flight gesture transaction snapshot ensuring 1 undo entry per gesture.
#[derive(Debug, Clone)]
pub struct ActiveGesture {
    #[allow(dead_code)]
    pub label: String,
    pub baseline_manifest: ProjectManifest,
    pub dirty: bool,
}

/// Command palette descriptor referencing a verified `anakot-core` command ID.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaletteEntry {
    pub command_id: &'static str,
    pub label: &'static str,
    pub category: CommandCategory,
    pub shortcut_hint: Option<&'static str>,
}

/// Editor keyboard shortcut bound directly to a registered command ID.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandShortcut {
    pub command_id: &'static str,
    pub key: &'static str,
    pub primary: bool,
    pub shift: bool,
    pub alt: bool,
}

impl CommandShortcut {
    pub fn matches(self, key: &KeyAction, mods: Modifiers) -> bool {
        if self.primary != mods.primary() || self.shift != mods.shift || self.alt != mods.alt {
            return false;
        }
        match key {
            KeyAction::Character(ch) => ch.eq_ignore_ascii_case(self.key),
            _ => false,
        }
    }
}

/// Non-conflicting command shortcuts layered alongside `crate::shortcuts::SHORTCUTS`.
pub const COMMAND_SHORTCUTS: &[CommandShortcut] = &[
    CommandShortcut {
        command_id: "node.group",
        key: "g",
        primary: true,
        shift: false,
        alt: false,
    },
    CommandShortcut {
        command_id: "node.ungroup",
        key: "g",
        primary: true,
        shift: true,
        alt: false,
    },
    CommandShortcut {
        command_id: "shape.outline_stroke",
        key: "o",
        primary: true,
        shift: true,
        alt: false,
    },
    CommandShortcut {
        command_id: "shape.flatten",
        key: "f",
        primary: true,
        shift: true,
        alt: false,
    },
    CommandShortcut {
        command_id: "layout.enable",
        key: "a",
        primary: false,
        shift: true,
        alt: false,
    },
];

/// Return matching registered command ID for a key press, if any.
pub fn match_command_shortcut(key: &KeyAction, mods: Modifiers) -> Option<&'static str> {
    COMMAND_SHORTCUTS
        .iter()
        .find(|s| s.matches(key, mods))
        .map(|s| s.command_id)
}

/// Curated command palette entries backed strictly by `anakot_core::list_commands()`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn palette_entries() -> Vec<PaletteEntry> {
    let hint_for = |id: &str| -> Option<&'static str> {
        match id {
            "node.group" => Some("Ctrl+G"),
            "node.ungroup" => Some("Ctrl+Shift+G"),
            "shape.outline_stroke" => Some("Ctrl+Shift+O"),
            "shape.flatten" => Some("Ctrl+Shift+F"),
            "layout.enable" => Some("Shift+A"),
            _ => None,
        }
    };
    list_commands()
        .iter()
        .map(|spec: &CommandSpec| PaletteEntry {
            command_id: spec.id,
            label: spec.summary,
            category: spec.category,
            shortcut_hint: hint_for(spec.id),
        })
        .collect()
}

/// Owns `TextEngine`, `LayoutEngine`, and active gesture undo-coalescing state.
pub struct EditorCommandRunner {
    text_engine: TextEngine,
    layout_engine: LayoutEngine,
    active_gesture: Option<ActiveGesture>,
}

impl Default for EditorCommandRunner {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(dead_code)]
impl EditorCommandRunner {
    pub fn new() -> Self {
        Self {
            text_engine: TextEngine::new(),
            layout_engine: LayoutEngine::new(),
            active_gesture: None,
        }
    }

    pub fn is_gesture_active(&self) -> bool {
        self.active_gesture.is_some()
    }

    pub fn active_gesture_label(&self) -> Option<&str> {
        self.active_gesture.as_ref().map(|g| g.label.as_str())
    }

    pub fn text_engine(&self) -> &TextEngine {
        &self.text_engine
    }

    pub fn layout_engine(&self) -> &LayoutEngine {
        &self.layout_engine
    }

    /// Execute a single-shot command against `EditorState`, pushing exactly 1 undo entry.
    pub fn execute(
        &mut self,
        state: &mut EditorState,
        selection: &mut SceneSelection,
        id: &str,
        params: Value,
    ) -> Result<CommandOutcome, CommandError> {
        let mut next = state.manifest.clone();
        let outcome = {
            let mut services = CommandServices {
                text_measure: &self.text_engine,
                layout_runner: &self.layout_engine,
            };
            dispatch_command(&mut next, selection, &mut services, id, params)?
        };
        if self.active_gesture.is_some() {
            state.manifest = next.clone();
            state.history.replace_current(next);
            if let Some(g) = &mut self.active_gesture {
                g.dirty = true;
            }
        } else {
            state.commit_manifest(next);
        }
        Ok(outcome)
    }

    /// Begin a coalesced gesture transaction capturing `state.manifest` once.
    pub fn begin_gesture(&mut self, label: impl Into<String>, state: &EditorState) {
        self.begin_gesture_manifest(label, &state.manifest);
    }

    /// Apply a command inside the active gesture without pushing an undo snapshot.
    pub fn apply_gesture_command(
        &mut self,
        state: &mut EditorState,
        selection: &mut SceneSelection,
        id: &str,
        params: Value,
    ) -> Result<CommandOutcome, CommandError> {
        self.apply_gesture_manifest(&mut state.manifest, &mut state.history, selection, id, params)
    }

    /// Commit the active gesture, pushing **at most one** undo snapshot if state changed.
    pub fn commit_gesture(&mut self, state: &mut EditorState) -> bool {
        let Some(gesture) = self.active_gesture.take() else {
            return false;
        };
        if !gesture.dirty || state.manifest == gesture.baseline_manifest {
            state.manifest = gesture.baseline_manifest.clone();
            state.history.replace_current(gesture.baseline_manifest);
            return false;
        }
        let final_manifest = state.manifest.clone();
        state.history.replace_current(gesture.baseline_manifest);
        state.commit_manifest(final_manifest);
        true
    }

    /// Cancel the active gesture and restore baseline with **zero** undo entries pushed.
    pub fn cancel_gesture(&mut self, state: &mut EditorState) -> bool {
        self.cancel_gesture_manifest(&mut state.manifest, &mut state.history)
    }

    // ---- Headless manifest + HistoryStack helpers (used by tests & tools) ----

    pub fn execute_on_manifest(
        &mut self,
        manifest: &mut ProjectManifest,
        history: &mut HistoryStack<ProjectManifest>,
        selection: &mut SceneSelection,
        id: &str,
        params: Value,
    ) -> Result<CommandOutcome, CommandError> {
        let mut next = manifest.clone();
        let outcome = {
            let mut services = CommandServices {
                text_measure: &self.text_engine,
                layout_runner: &self.layout_engine,
            };
            dispatch_command(&mut next, selection, &mut services, id, params)?
        };
        normalize_manifest(&mut next);
        *manifest = next.clone();
        history.push(next);
        Ok(outcome)
    }

    pub fn begin_gesture_manifest(
        &mut self,
        label: impl Into<String>,
        manifest: &ProjectManifest,
    ) {
        self.active_gesture = Some(ActiveGesture {
            label: label.into(),
            baseline_manifest: manifest.clone(),
            dirty: false,
        });
    }

    pub fn apply_gesture_manifest(
        &mut self,
        manifest: &mut ProjectManifest,
        history: &mut HistoryStack<ProjectManifest>,
        selection: &mut SceneSelection,
        id: &str,
        params: Value,
    ) -> Result<CommandOutcome, CommandError> {
        if self.active_gesture.is_none() {
            return self.execute_on_manifest(manifest, history, selection, id, params);
        }
        let mut next = manifest.clone();
        let outcome = {
            let mut services = CommandServices {
                text_measure: &self.text_engine,
                layout_runner: &self.layout_engine,
            };
            dispatch_command(&mut next, selection, &mut services, id, params)?
        };
        *manifest = next.clone();
        history.replace_current(next);
        if let Some(g) = &mut self.active_gesture {
            g.dirty = true;
        }
        Ok(outcome)
    }

    pub fn commit_gesture_manifest(
        &mut self,
        manifest: &mut ProjectManifest,
        history: &mut HistoryStack<ProjectManifest>,
    ) -> bool {
        let Some(gesture) = self.active_gesture.take() else {
            return false;
        };
        if !gesture.dirty || *manifest == gesture.baseline_manifest {
            *manifest = gesture.baseline_manifest.clone();
            history.replace_current(gesture.baseline_manifest);
            return false;
        }
        let mut final_manifest = manifest.clone();
        normalize_manifest(&mut final_manifest);
        *manifest = final_manifest.clone();
        history.replace_current(gesture.baseline_manifest);
        history.push(final_manifest);
        true
    }

    pub fn cancel_gesture_manifest(
        &mut self,
        manifest: &mut ProjectManifest,
        history: &mut HistoryStack<ProjectManifest>,
    ) -> bool {
        let Some(gesture) = self.active_gesture.take() else {
            return false;
        };
        *manifest = gesture.baseline_manifest.clone();
        history.replace_current(gesture.baseline_manifest);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_core::create_demo_project;
    use serde_json::json;

    fn test_manifest() -> (ProjectManifest, HistoryStack<ProjectManifest>) {
        let m = create_demo_project().manifest;
        let h = HistoryStack::new(m.clone());
        (m, h)
    }

    #[test]
    fn palette_and_shortcuts_reference_only_registered_commands() {
        let registered: std::collections::HashSet<&str> =
            list_commands().iter().map(|s| s.id).collect();
        let palette = palette_entries();
        assert_eq!(palette.len(), registered.len());
        for entry in palette {
            assert!(registered.contains(entry.command_id), "{}", entry.command_id);
        }
        for sc in COMMAND_SHORTCUTS {
            assert!(registered.contains(sc.command_id), "{}", sc.command_id);
        }
        let mods = Modifiers {
            ctrl: true,
            shift: true,
            alt: false,
            meta: false,
        };
        assert_eq!(
            match_command_shortcut(&KeyAction::Character("o".into()), mods),
            Some("shape.outline_stroke")
        );
    }

    #[test]
    fn gesture_coalesces_many_commands_into_single_undo_entry() {
        let mut runner = EditorCommandRunner::new();
        let (mut manifest, mut history) = test_manifest();
        let mut sel = SceneSelection::default();

        let created = runner
            .execute_on_manifest(
                &mut manifest,
                &mut history,
                &mut sel,
                "node.create",
                json!({ "x": 10.0, "y": 20.0, "width": 100.0, "height": 50.0 }),
            )
            .expect("create");
        let nid = created.created_ids[0];
        assert_eq!(history.undo_len(), 1);

        runner.begin_gesture_manifest("Move node", &manifest);
        for step in 1..=5 {
            runner
                .apply_gesture_manifest(
                    &mut manifest,
                    &mut history,
                    &mut sel,
                    "node.set_transform",
                    json!({ "nodeId": nid, "x": 10.0 + step as f64 * 10.0, "y": 20.0 }),
                )
                .expect("move step");
            assert_eq!(history.undo_len(), 1, "mid-gesture must not push undo");
        }
        assert!(runner.commit_gesture_manifest(&mut manifest, &mut history));
        assert_eq!(history.undo_len(), 2, "commit must push exactly 1 undo");
        assert_eq!(manifest.scene.get(nid).unwrap().transform.x, 60.0);

        let prev = history.undo().unwrap().clone();
        assert_eq!(prev.scene.get(nid).unwrap().transform.x, 10.0);
    }

    #[test]
    fn cancel_and_noop_gestures_push_zero_undo_entries() {
        let mut runner = EditorCommandRunner::new();
        let (mut manifest, mut history) = test_manifest();
        let mut sel = SceneSelection::default();

        let nid = runner
            .execute_on_manifest(
                &mut manifest,
                &mut history,
                &mut sel,
                "node.create",
                json!({ "x": 0.0, "y": 0.0, "width": 80.0, "height": 40.0 }),
            )
            .unwrap()
            .created_ids[0];
        assert_eq!(history.undo_len(), 1);

        // Cancel restores baseline with 0 extra entries.
        runner.begin_gesture_manifest("Cancelled drag", &manifest);
        runner
            .apply_gesture_manifest(
                &mut manifest,
                &mut history,
                &mut sel,
                "node.set_transform",
                json!({ "nodeId": nid, "x": 200.0 }),
            )
            .unwrap();
        assert!(runner.cancel_gesture_manifest(&mut manifest, &mut history));
        assert_eq!(history.undo_len(), 1);
        assert_eq!(manifest.scene.get(nid).unwrap().transform.x, 0.0);

        // No-op commit pushes 0 extra entries.
        runner.begin_gesture_manifest("No-op", &manifest);
        assert!(!runner.commit_gesture_manifest(&mut manifest, &mut history));
        assert_eq!(history.undo_len(), 1);
    }
}
