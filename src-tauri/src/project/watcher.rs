//! Live project filesystem watcher.
//!
//! External edits (typically from a desktop AI coding agent) are streamed back
//! to the frontend as `project:external-update` / `motion:file-changed` events.
//! Writes performed by the studio itself are registered in a short-lived
//! SHA-256 suppression cache so they never echo back as "external" updates.

use crate::models::project::{normalize_manifest, MotionFileEntry, ProjectManifest};
use crate::project::workspace::{self, MOTION_DIR_NAME, PROJECT_FILE_NAME};
use chrono::{DateTime, SecondsFormat, Utc};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use thiserror::Error;

/// How long a self-write hash stays suppressed.
pub const DEFAULT_SUPPRESSION_TTL: Duration = Duration::from_secs(2);
/// Duplicate events for the same path inside this window are coalesced.
pub const EVENT_DEBOUNCE_WINDOW: Duration = Duration::from_millis(120);

/// A change observed on disk that should be forwarded to the frontend.
#[derive(Debug, Clone, PartialEq)]
pub enum ProjectWatchEvent {
    ProjectUpdated(ProjectManifest),
    MotionFileChanged(MotionFileEntry),
}

#[derive(Debug, Error)]
pub enum WatcherError {
    #[error("failed to start project watcher: {0}")]
    Notify(#[from] notify::Error),
    #[error("failed to read project change: {0}")]
    Io(#[from] std::io::Error),
    #[error("project root does not exist: {0}")]
    MissingRoot(String),
}

/// SHA-256 of file content, hex encoded.
pub fn content_hash(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    hex::encode(hasher.finalize())
}

/// Absolute, symlink-resolved path used as a cache key.
pub fn normalize_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = path.canonicalize() {
        return canonical;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        if let Ok(canonical_parent) = parent.canonicalize() {
            return canonical_parent.join(name);
        }
    }
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    }
}

#[derive(Debug, Default)]
struct SuppressionInner {
    /// path -> [(content hash, inserted at)]
    entries: HashMap<PathBuf, Vec<(String, Instant)>>,
}

/// TTL cache of self-written content hashes, keyed by path.
#[derive(Debug)]
pub struct SuppressionCache {
    ttl: Duration,
    inner: Mutex<SuppressionInner>,
}

impl Default for SuppressionCache {
    fn default() -> Self {
        Self::new(DEFAULT_SUPPRESSION_TTL)
    }
}

impl SuppressionCache {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            inner: Mutex::new(SuppressionInner::default()),
        }
    }

    /// Remember that the studio wrote `content` to `path`.
    pub fn suppress(&self, path: impl AsRef<Path>, content: &str) {
        self.suppress_hash(path.as_ref(), content_hash(content));
    }

    /// Remember an already-computed content hash for `path`.
    pub fn suppress_hash(&self, path: &Path, hash: String) {
        let key = normalize_path(path);
        let mut inner = lock(&self.inner);
        inner
            .entries
            .entry(key)
            .or_default()
            .push((hash, Instant::now()));
    }

    /// True when `content` was written by the studio within the TTL.
    pub fn is_suppressed(&self, path: impl AsRef<Path>, content: &str) -> bool {
        let key = normalize_path(path.as_ref());
        let hash = content_hash(content);
        let mut inner = lock(&self.inner);
        prune_expired(&mut inner, self.ttl);

        inner
            .entries
            .get(&key)
            .map(|hashes| hashes.iter().any(|(cached, _)| cached == &hash))
            .unwrap_or(false)
    }

    /// Drop expired entries (also happens lazily during lookups).
    pub fn prune(&self) {
        prune_expired(&mut lock(&self.inner), self.ttl);
    }

    pub fn clear(&self) {
        lock(&self.inner).entries.clear();
    }

    pub fn ttl(&self) -> Duration {
        self.ttl
    }
}

fn prune_expired(inner: &mut SuppressionInner, ttl: Duration) {
    inner.entries.retain(|_, hashes| {
        hashes.retain(|(_, inserted)| inserted.elapsed() < ttl);
        !hashes.is_empty()
    });
}

/// A running recursive watcher over a project root.
///
/// Dropping the handle stops watching (the `notify` watcher is closed).
pub struct ProjectWatcher {
    _watcher: RecommendedWatcher,
    suppression: Arc<SuppressionCache>,
    root: PathBuf,
}

impl ProjectWatcher {
    /// Start watching `root` and invoke `handler` for external changes.
    pub fn start<F>(
        root: impl AsRef<Path>,
        suppression: Arc<SuppressionCache>,
        mut handler: F,
    ) -> Result<Self, WatcherError>
    where
        F: FnMut(ProjectWatchEvent) + Send + 'static,
    {
        let root = normalize_path(root.as_ref());
        if !root.is_dir() {
            return Err(WatcherError::MissingRoot(root.display().to_string()));
        }

        let watch_root = root.clone();
        let watch_suppression = Arc::clone(&suppression);
        let debounce: Arc<Mutex<HashMap<PathBuf, Instant>>> = Arc::new(Mutex::new(HashMap::new()));

        let mut watcher = notify::recommended_watcher(move |result: notify::Result<Event>| {
            let Ok(event) = result else {
                return;
            };
            if matches!(event.kind, EventKind::Access(_)) {
                return;
            }

            for path in event.paths {
                let Some(payload) = process_path(&watch_root, &watch_suppression, &path) else {
                    continue;
                };

                let key = normalize_path(&path);
                let now = Instant::now();
                {
                    let mut seen = lock(&debounce);
                    seen.retain(|_, at| now.duration_since(*at) < Duration::from_secs(5));
                    if let Some(last) = seen.get(&key) {
                        if now.duration_since(*last) < EVENT_DEBOUNCE_WINDOW {
                            continue;
                        }
                    }
                    seen.insert(key, now);
                }

                handler(payload);
            }
        })?;

        watcher.watch(&root, RecursiveMode::Recursive)?;

        Ok(Self {
            _watcher: watcher,
            suppression,
            root,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn suppression(&self) -> &Arc<SuppressionCache> {
        &self.suppression
    }
}

/// Map a raw filesystem path to a frontend-facing event, or `None` when the
/// file is irrelevant, missing, suppressed, or not yet valid JSON.
fn process_path(
    root: &Path,
    suppression: &SuppressionCache,
    path: &Path,
) -> Option<ProjectWatchEvent> {
    let normalized = normalize_path(path);
    if !normalized.starts_with(root) {
        return None;
    }
    let relative = normalized.strip_prefix(root).ok()?;

    if relative == Path::new(PROJECT_FILE_NAME) {
        let content = std::fs::read_to_string(&normalized).ok()?;
        if suppression.is_suppressed(&normalized, &content) {
            return None;
        }
        let mut manifest: ProjectManifest = serde_json::from_str(&content).ok()?;
        normalize_manifest(&mut manifest);
        return Some(ProjectWatchEvent::ProjectUpdated(manifest));
    }

    let is_motion = relative
        .components()
        .next()
        .map(|component| component.as_os_str() == MOTION_DIR_NAME)
        .unwrap_or(false);
    if is_motion && is_motion_source(relative) {
        let content = std::fs::read_to_string(&normalized).ok()?;
        if suppression.is_suppressed(&normalized, &content) {
            return None;
        }
        let updated_at = std::fs::metadata(&normalized)
            .ok()
            .and_then(|meta| meta.modified().ok())
            .map(to_rfc3339);
        return Some(ProjectWatchEvent::MotionFileChanged(MotionFileEntry {
            relative_path: to_slash(relative),
            content,
            updated_at,
        }));
    }

    None
}

fn is_motion_source(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| ext.eq_ignore_ascii_case("ts") || ext.eq_ignore_ascii_case("tsx"))
        .unwrap_or(false)
}

fn to_slash(path: &Path) -> String {
    path.components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn to_rfc3339(time: std::time::SystemTime) -> String {
    DateTime::<Utc>::from(time).to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Convenience: suppress the current serialized manifest before saving it.
pub fn suppress_manifest(
    suppression: &SuppressionCache,
    manifest: &ProjectManifest,
) -> Result<String, crate::project::workspace::WorkspaceError> {
    let content = workspace::serialize_manifest(manifest)?;
    suppression.suppress(
        Path::new(manifest.root_dir.trim()).join(PROJECT_FILE_NAME),
        &content,
    );
    Ok(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
    use std::time::Duration;

    fn start_watcher(
        root: &Path,
        suppression: Arc<SuppressionCache>,
    ) -> (ProjectWatcher, Receiver<ProjectWatchEvent>) {
        let (tx, rx) = mpsc::channel();
        let watcher = ProjectWatcher::start(root, suppression, move |event| {
            let _ = tx.send(event);
        })
        .unwrap();
        (watcher, rx)
    }

    fn recv_event(rx: &Receiver<ProjectWatchEvent>) -> ProjectWatchEvent {
        rx.recv_timeout(Duration::from_secs(5))
            .expect("expected a watcher event")
    }

    #[test]
    fn content_hash_is_stable_and_content_specific() {
        assert_eq!(content_hash("abc"), content_hash("abc"));
        assert_ne!(content_hash("abc"), content_hash("abd"));
        assert_eq!(content_hash("abc").len(), 64);
    }

    #[test]
    fn suppression_cache_matches_only_same_content() {
        let cache = SuppressionCache::default();
        let path = std::env::temp_dir().join("cutcode-suppression-test.json");

        cache.suppress(&path, "{\"a\":1}");
        assert!(cache.is_suppressed(&path, "{\"a\":1}"));
        assert!(!cache.is_suppressed(&path, "{\"a\":2}"));
    }

    #[test]
    fn suppression_cache_expires_after_ttl() {
        let cache = SuppressionCache::new(Duration::from_millis(40));
        let path = std::env::temp_dir().join("cutcode-suppression-ttl.json");

        cache.suppress(&path, "payload");
        assert!(cache.is_suppressed(&path, "payload"));
        std::thread::sleep(Duration::from_millis(80));
        assert!(!cache.is_suppressed(&path, "payload"));
    }

    #[test]
    fn watcher_emits_external_project_update() {
        let tmp = tempfile::tempdir().unwrap();
        let mut manifest = workspace::create_project(tmp.path(), "Watched").unwrap();
        let (_watcher, rx) = start_watcher(tmp.path(), Arc::new(SuppressionCache::default()));

        manifest.name = "Edited by Agent".to_string();
        workspace::save_project(&manifest).unwrap();

        match recv_event(&rx) {
            ProjectWatchEvent::ProjectUpdated(updated) => {
                assert_eq!(updated.name, "Edited by Agent");
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn watcher_suppresses_studio_saves() {
        let tmp = tempfile::tempdir().unwrap();
        let manifest = workspace::create_project(tmp.path(), "Self Save").unwrap();
        let suppression = Arc::new(SuppressionCache::default());
        let (_watcher, rx) = start_watcher(tmp.path(), Arc::clone(&suppression));

        let content = suppress_manifest(&suppression, &manifest).unwrap();
        workspace::write_project_file(tmp.path(), &content).unwrap();

        match rx.recv_timeout(Duration::from_millis(700)) {
            Err(RecvTimeoutError::Timeout) => {}
            other => panic!("self-save should not emit an event, got {other:?}"),
        }
    }

    #[test]
    fn watcher_emits_motion_file_changes() {
        let tmp = tempfile::tempdir().unwrap();
        workspace::create_project(tmp.path(), "Motion Watch").unwrap();
        let (_watcher, rx) = start_watcher(tmp.path(), Arc::new(SuppressionCache::default()));

        let entry = workspace::write_motion_file(
            tmp.path(),
            "motion/kinetic-title.ts",
            "export function render(ctx) { ctx.fillRect(0, 0, 1, 1); }",
        )
        .unwrap();

        match recv_event(&rx) {
            ProjectWatchEvent::MotionFileChanged(changed) => {
                assert_eq!(changed.relative_path, "motion/kinetic-title.ts");
                assert_eq!(changed.content, entry.content);
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn watcher_ignores_unrelated_files() {
        let tmp = tempfile::tempdir().unwrap();
        workspace::create_project(tmp.path(), "Ignore").unwrap();
        let (_watcher, rx) = start_watcher(tmp.path(), Arc::new(SuppressionCache::default()));

        std::fs::write(tmp.path().join("notes.txt"), "hello").unwrap();

        match rx.recv_timeout(Duration::from_millis(600)) {
            Err(RecvTimeoutError::Timeout) => {}
            other => panic!("unrelated file should be ignored, got {other:?}"),
        }
    }

    #[test]
    fn watcher_rejects_missing_root() {
        let tmp = tempfile::tempdir().unwrap();
        match ProjectWatcher::start(
            tmp.path().join("missing"),
            Arc::new(SuppressionCache::default()),
            |_| {},
        ) {
            Ok(_) => panic!("expected missing root to fail"),
            Err(err) => assert!(matches!(err, WatcherError::MissingRoot(_))),
        }
    }
}
