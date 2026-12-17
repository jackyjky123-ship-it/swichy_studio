//! Project workspace persistence and live filesystem watcher (Task 2).
//!
//! Tauri commands exposed to the frontend:
//! - `create_project`, `open_project`, `save_project`
//! - `read_motion_files`, `write_motion_file`
//!
//! Events emitted back to the frontend:
//! - `project:external-update` (`ProjectManifest`)
//! - `motion:file-changed` (`MotionFileEntry`)

pub mod watcher;
pub mod workspace;

use crate::models::project::{MotionFileEntry, ProjectManifest};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;
use tauri::{AppHandle, Emitter, State};
use watcher::{ProjectWatchEvent, ProjectWatcher, SuppressionCache, DEFAULT_SUPPRESSION_TTL};

pub const EVENT_PROJECT_EXTERNAL_UPDATE: &str = "project:external-update";
pub const EVENT_MOTION_FILE_CHANGED: &str = "motion:file-changed";

/// Managed state holding the suppression cache and the active watcher.
pub struct ProjectWatcherState {
    suppression: Arc<SuppressionCache>,
    watcher: Mutex<Option<ProjectWatcher>>,
}

impl Default for ProjectWatcherState {
    fn default() -> Self {
        Self::with_ttl(DEFAULT_SUPPRESSION_TTL)
    }
}

impl ProjectWatcherState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_ttl(ttl: Duration) -> Self {
        Self {
            suppression: Arc::new(SuppressionCache::new(ttl)),
            watcher: Mutex::new(None),
        }
    }

    pub fn suppression(&self) -> &Arc<SuppressionCache> {
        &self.suppression
    }

    /// Start (or restart) watching `root`, emitting project events to the app.
    pub fn watch(&self, app: AppHandle, root: impl AsRef<Path>) -> Result<(), String> {
        let suppression = Arc::clone(&self.suppression);
        let app_handle = app.clone();

        let watcher = ProjectWatcher::start(root, suppression, move |event| match event {
            ProjectWatchEvent::ProjectUpdated(manifest) => {
                let _ = app_handle.emit(EVENT_PROJECT_EXTERNAL_UPDATE, manifest);
            }
            ProjectWatchEvent::MotionFileChanged(entry) => {
                let _ = app_handle.emit(EVENT_MOTION_FILE_CHANGED, entry);
            }
        })
        .map_err(|err| err.to_string())?;

        *lock(&self.watcher) = Some(watcher);
        Ok(())
    }

    pub fn stop(&self) {
        *lock(&self.watcher) = None;
    }

    pub fn is_watching(&self) -> bool {
        lock(&self.watcher).is_some()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn to_error(err: impl std::fmt::Display) -> String {
    err.to_string()
}

#[tauri::command]
pub fn create_project(
    app: AppHandle,
    state: State<'_, ProjectWatcherState>,
    root_dir: String,
    name: String,
) -> Result<ProjectManifest, String> {
    let manifest = workspace::create_project(&root_dir, &name).map_err(to_error)?;
    state.watch(app, &manifest.root_dir)?;
    Ok(manifest)
}

#[tauri::command]
pub fn open_project(
    app: AppHandle,
    state: State<'_, ProjectWatcherState>,
    root_dir: String,
) -> Result<ProjectManifest, String> {
    let manifest = workspace::open_project(&root_dir).map_err(to_error)?;
    state.watch(app, &manifest.root_dir)?;
    Ok(manifest)
}

#[tauri::command]
pub fn save_project(
    state: State<'_, ProjectWatcherState>,
    manifest: ProjectManifest,
) -> Result<String, String> {
    let root = Path::new(manifest.root_dir.trim()).to_path_buf();
    let content = workspace::serialize_manifest(&manifest).map_err(to_error)?;

    // Suppress the watcher echo before the atomic write lands on disk.
    state
        .suppression()
        .suppress(workspace::project_file(&root), &content);
    workspace::write_project_file(&root, &content).map_err(to_error)?;

    Ok(workspace::project_file(&root)
        .to_string_lossy()
        .into_owned())
}

#[tauri::command]
pub fn read_motion_files(root_dir: String) -> Result<Vec<MotionFileEntry>, String> {
    workspace::read_motion_files(&root_dir).map_err(to_error)
}

#[tauri::command]
pub fn write_motion_file(
    state: State<'_, ProjectWatcherState>,
    root_dir: String,
    relative_path: String,
    content: String,
) -> Result<MotionFileEntry, String> {
    let root = Path::new(&root_dir);
    let target = workspace::resolve_motion_path(root, &relative_path).map_err(to_error)?;
    state.suppression().suppress(&target, &content);
    workspace::write_motion_file(root, &relative_path, &content).map_err(to_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watcher_state_tracks_lifecycle() {
        let state = ProjectWatcherState::default();
        assert!(!state.is_watching());
        state.stop();
        assert!(!state.is_watching());
    }

    #[test]
    fn suppression_cache_is_shared() {
        let state = ProjectWatcherState::with_ttl(Duration::from_millis(50));
        let path = std::env::temp_dir().join("cutcode-state-suppression.json");
        state.suppression().suppress(&path, "content");
        assert!(state.suppression().is_suppressed(&path, "content"));
        std::thread::sleep(Duration::from_millis(80));
        assert!(!state.suppression().is_suppressed(&path, "content"));
    }
}
