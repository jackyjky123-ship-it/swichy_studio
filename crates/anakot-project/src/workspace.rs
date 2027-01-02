//! Atomic project workspace persistence for `project.json`, `motion/*.motion.json`,
//! and `.ai-editor/` studio metadata.

use anakot_core::{
    normalize_manifest, normalized_manifest, AgentHistoryEntry, ChatImageAttachment,
    LearnedSkillEntry, LearnedSkillProposal, MotionFileEntry, MotionScene, ProjectManifest,
    ProjectPreferences, Track, TrackKind,
};
use base64::Engine as _;
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use thiserror::Error;

pub const PROJECT_FILE_NAME: &str = "project.json";
pub const MOTION_DIR_NAME: &str = "motion";
pub const AI_EDITOR_DIR_NAME: &str = ".ai-editor";
pub const CHAT_HISTORY_FILE_NAME: &str = "chat_history.json";
pub const CONVERSATION_FILE_NAME: &str = "CONVERSATION.md";
pub const PREFERENCES_FILE_NAME: &str = "preferences.json";
pub const ATTACHMENTS_DIR_NAME: &str = "attachments";
pub const EXPORT_OVERLAYS_DIR_NAME: &str = "export_overlays";
pub const LEARNED_SKILLS_PENDING_REL_DIR: &str = ".ai-editor/skills/learned/pending";
pub const LEARNED_SKILLS_REGISTRY_FILE_NAME: &str = "registry.json";
pub const MAX_CHAT_HISTORY_ENTRIES: usize = 200;
pub const MAX_ATTACHMENT_BYTES: usize = 10 * 1024 * 1024;
const MAX_ATTACHMENT_BASE64_LEN: usize = 14 * 1024 * 1024;
pub const MAX_PROPOSAL_FILE_BYTES: u64 = 512 * 1024;
const MAX_HISTORY_CONTENT_CHARS: usize = 32_000;
const MAX_HISTORY_ERROR_CHARS: usize = 4_000;
const REDACTED_SECRET_PLACEHOLDER: &str = "[REDACTED]";

pub const SCAFFOLD_DIRS: [&str; 6] = [
    "assets/video",
    "assets/audio",
    "assets/refs",
    "motion",
    "templates",
    ".ai-editor",
];

const AGENT_GUIDE_TEMPLATE: &str = r#"# Anakot Native — AI Agent Guide

Project: **{{project_name}}**

This folder is a pure-Rust **Anakot Native** project watched live by the studio.
Edits to `motion/*.motion.json` and `project.json` hot-reload directly onto the
60fps `wgpu` stage and timeline in real time.

## Mandatory Scene-by-Scene Incremental Commits
When creating multi-scene motion videos:
1. Author Scene 1 -> write `motion/scene-1.motion.json` -> atomically update `project.json` adding Scene 1's clip.
2. Immediately proceed to Scene 2 -> write `motion/scene-2.motion.json` -> atomically update `project.json`.
3. Repeat per scene so the user watches every scene materialize live in Follow-AI mode!

Before editing, read `.ai-editor/CONTEXT.md`, `.ai-editor/CONVERSATION.md`, and
`.ai-editor/skills/cutcode-video-editor/SKILL.md`.
"#;

#[derive(Debug, Error)]
pub enum WorkspaceError {
    #[error("project already exists at {0}")]
    ProjectExists(String),
    #[error("project.json not found in {0}")]
    ProjectNotFound(String),
    #[error("invalid project: {0}")]
    InvalidProject(String),
    #[error("invalid project name: {0}")]
    InvalidName(String),
    #[error("path escapes the project directory: {0}")]
    PathTraversal(String),
    #[error("invalid path: {0}")]
    InvalidPath(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

fn scrub_aizasy_tokens(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(idx) = rest.find("AIzaSy") {
        out.push_str(&rest[..idx]);
        let after = &rest[idx..];
        let token_len = after
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-')
            .count();
        if token_len >= 10 {
            out.push_str(REDACTED_SECRET_PLACEHOLDER);
            rest = &after[token_len..];
        } else {
            let take = token_len.max(6);
            out.push_str(&after[..take]);
            rest = &after[take..];
        }
    }
    out.push_str(rest);
    out
}

pub fn scrub_sensitive_text_with(text: &str, secrets: &[String]) -> String {
    let scrubbed = anakot_tts::gemini_client::scrub_secrets(text, secrets);
    scrub_aizasy_tokens(&scrubbed)
}

pub fn scrub_sensitive_text(text: &str) -> String {
    let secrets = anakot_tts::gemini_client::all_configured_secrets();
    scrub_sensitive_text_with(text, &secrets)
}

/// Resolve a relative project root into the user cache workspace directory so
/// in-memory/demo projects never scatter files into the current working directory.
pub fn resolve_project_workspace(project_root: &str) -> PathBuf {
    let trimmed = project_root.trim();
    let path = Path::new(trimmed);
    if path.is_absolute() {
        return path.to_path_buf();
    }
    let base = dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("anakot")
        .join("workspaces");
    let mut safe = PathBuf::new();
    for component in path.components() {
        if let Component::Normal(part) = component {
            safe.push(part);
        }
    }
    if safe.as_os_str().is_empty() {
        safe.push("default-project");
    }
    base.join(safe)
}

pub fn project_file(root_dir: &Path) -> PathBuf {
    root_dir.join(PROJECT_FILE_NAME)
}

/// Default Shrimply-style NLE tracks (`V2`, `V1`, `A1`, `A2`).
pub fn default_tracks() -> Vec<Track> {
    [
        ("track-v2", TrackKind::Video, "V2"),
        ("track-v1", TrackKind::Video, "V1"),
        ("track-a1", TrackKind::Audio, "A1"),
        ("track-a2", TrackKind::Audio, "A2"),
    ]
    .into_iter()
    .enumerate()
    .map(|(order, (id, kind, name))| Track {
        id: id.to_string(),
        kind,
        name: name.to_string(),
        muted: false,
        hidden: false,
        locked: false,
        order: order as i32,
        channel: Some(4 - order as i32),
    })
    .collect()
}

fn prepare_root(root_dir: &Path) -> Result<PathBuf, WorkspaceError> {
    if root_dir.as_os_str().is_empty() {
        return Err(WorkspaceError::InvalidPath(
            "project root cannot be empty".to_string(),
        ));
    }
    let abs = if root_dir.is_absolute() {
        root_dir.to_path_buf()
    } else {
        std::env::current_dir()?.join(root_dir)
    };
    fs::create_dir_all(&abs)?;
    Ok(fs::canonicalize(&abs).unwrap_or(abs))
}

fn validate_manifest(manifest: &ProjectManifest) -> Result<(), WorkspaceError> {
    if manifest.name.trim().is_empty() {
        return Err(WorkspaceError::InvalidName(
            "project name cannot be empty".to_string(),
        ));
    }
    if manifest.width == 0 || manifest.height == 0 {
        return Err(WorkspaceError::InvalidProject(
            "canvas dimensions must be positive".to_string(),
        ));
    }
    if !manifest.fps.is_finite() || manifest.fps <= 0.0 {
        return Err(WorkspaceError::InvalidProject(
            "fps must be positive".to_string(),
        ));
    }
    let track_ids: HashSet<&str> = manifest.tracks.iter().map(|t| t.id.as_str()).collect();
    for clip in &manifest.clips {
        if !track_ids.contains(clip.track_id.as_str()) {
            return Err(WorkspaceError::InvalidProject(format!(
                "clip `{}` references unknown track `{}`",
                clip.id, clip.track_id
            )));
        }
    }
    Ok(())
}

/// Create a new project folder with default 1920x1080 @ 30fps settings.
pub fn create_project(
    root_dir: impl AsRef<Path>,
    name: &str,
) -> Result<ProjectManifest, WorkspaceError> {
    create_project_with_settings(root_dir, name, 1920, 1080, 30.0)
}

/// Create a new project folder with explicit canvas dimensions and frame rate,
/// scaffolding assets, motion, `project.json`, and `AGENT_GUIDE.md`.
pub fn create_project_with_settings(
    root_dir: impl AsRef<Path>,
    name: &str,
    width: u32,
    height: u32,
    fps: f64,
) -> Result<ProjectManifest, WorkspaceError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(WorkspaceError::InvalidName(
            "project name cannot be empty".to_string(),
        ));
    }
    if width == 0 || height == 0 {
        return Err(WorkspaceError::InvalidProject(
            "canvas dimensions must be positive".to_string(),
        ));
    }
    if !fps.is_finite() || fps <= 0.0 {
        return Err(WorkspaceError::InvalidProject(
            "fps must be positive".to_string(),
        ));
    }
    let root = prepare_root(root_dir.as_ref())?;
    let manifest_path = project_file(&root);
    if manifest_path.exists() {
        return Err(WorkspaceError::ProjectExists(root.display().to_string()));
    }

    for dir in SCAFFOLD_DIRS {
        fs::create_dir_all(root.join(dir))?;
    }

    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    let mut manifest = ProjectManifest {
        version: anakot_core::MANIFEST_V3_VERSION.to_string(),
        id: format!("proj_{}", uuid::Uuid::new_v4().simple()),
        name: name.to_string(),
        root_dir: root.to_string_lossy().into_owned(),
        width,
        height,
        fps,
        tracks: default_tracks(),
        clips: Vec::new(),
        templates: Vec::new(),
        markers: None,
        start_frame: None,
        end_frame: None,
        preview_range: None,
        color_management: None,
        default_font_family: None,
        scene: anakot_core::SceneStore::default(),
        created_at: now.clone(),
        updated_at: now,
    };
    normalize_manifest(&mut manifest);

    let content = serialize_manifest(&manifest)?;
    atomic_write(&manifest_path, &content)?;
    atomic_write(
        &root.join(AI_EDITOR_DIR_NAME).join("AGENT_GUIDE.md"),
        &AGENT_GUIDE_TEMPLATE.replace("{{project_name}}", name),
    )?;
    Ok(manifest)
}

/// Open an existing project, rebasing `rootDir` onto the folder it was found in.
pub fn open_project(root_dir: impl AsRef<Path>) -> Result<ProjectManifest, WorkspaceError> {
    let root = prepare_root(root_dir.as_ref())?;
    let manifest_path = project_file(&root);
    if !manifest_path.exists() {
        return Err(WorkspaceError::ProjectNotFound(root.display().to_string()));
    }
    let content = fs::read_to_string(&manifest_path)?;
    let mut manifest: ProjectManifest = serde_json::from_str(&content)?;
    normalize_manifest(&mut manifest);
    validate_manifest(&manifest)?;
    manifest.root_dir = root.to_string_lossy().into_owned();
    Ok(manifest)
}

pub fn serialize_manifest(manifest: &ProjectManifest) -> Result<String, WorkspaceError> {
    let mut normalized = normalized_manifest(manifest.clone());
    anakot_core::prepare_v3_save(&mut normalized);
    validate_manifest(&normalized)?;
    let mut json = serde_json::to_string_pretty(&normalized)?;
    json.push('\n');
    Ok(json)
}

pub fn save_project(manifest: &ProjectManifest) -> Result<String, WorkspaceError> {
    let content = serialize_manifest(manifest)?;
    let root = PathBuf::from(manifest.root_dir.trim());
    write_project_file(&root, &content)?;
    Ok(project_file(&root).to_string_lossy().into_owned())
}

pub fn write_project_file(root_dir: &Path, content: &str) -> Result<(), WorkspaceError> {
    let root = prepare_root(root_dir)?;
    atomic_write(&project_file(&root), content)
}

fn copy_dir_regular_files_no_symlinks(src: &Path, dst: &Path) -> Result<(), WorkspaceError> {
    if !src.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let child = entry.path();
        let meta = fs::symlink_metadata(&child)?;
        if meta.file_type().is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if meta.is_dir() {
            copy_dir_regular_files_no_symlinks(&child, &target)?;
        } else if meta.is_file() {
            fs::copy(&child, &target)?;
        }
    }
    Ok(())
}

/// Save a project into `dest_dir` ("Save As…"):
/// - Scaffolds standard Anakot directories and `.ai-editor/AGENT_GUIDE.md` if absent.
/// - Copies regular files from `<source_root>/motion/` and `<source_root>/assets/`
///   (skipping symlinks; external absolute media paths remain as references).
/// - Writes all `in_memory_scenes` into `<dest_dir>/motion/`.
/// - Writes normalized `project.json` atomically with `root_dir` rebased to `dest_dir`.
/// - Rejects saving into a nested subfolder inside `source_root`.
pub fn save_project_as(
    dest_dir: impl AsRef<Path>,
    source_root: Option<&Path>,
    manifest: &ProjectManifest,
    in_memory_scenes: &BTreeMap<String, MotionScene>,
) -> Result<ProjectManifest, WorkspaceError> {
    let dest = prepare_root(dest_dir.as_ref())?;
    let canon_source = source_root.and_then(|s| fs::canonicalize(s).ok());
    if let Some(ref src) = canon_source {
        if dest != *src && dest.starts_with(src) {
            return Err(WorkspaceError::InvalidPath(
                "cannot save project inside its own source folder".to_string(),
            ));
        }
    }

    for dir in SCAFFOLD_DIRS {
        fs::create_dir_all(dest.join(dir))?;
    }

    let guide_path = dest.join(AI_EDITOR_DIR_NAME).join("AGENT_GUIDE.md");
    if !guide_path.exists() {
        atomic_write(
            &guide_path,
            &AGENT_GUIDE_TEMPLATE.replace("{{project_name}}", manifest.name.trim()),
        )?;
    }

    if let Some(ref src) = canon_source {
        if *src != dest {
            copy_dir_regular_files_no_symlinks(
                &src.join(MOTION_DIR_NAME),
                &dest.join(MOTION_DIR_NAME),
            )?;
            copy_dir_regular_files_no_symlinks(&src.join("assets"), &dest.join("assets"))?;
        }
    }

    for (rel_path, scene) in in_memory_scenes {
        write_motion_scene(&dest, rel_path, scene)?;
    }

    let mut saved = manifest.clone();
    saved.root_dir = dest.to_string_lossy().into_owned();
    saved.updated_at = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    normalize_manifest(&mut saved);
    let content = serialize_manifest(&saved)?;
    write_project_file(&dest, &content)?;
    Ok(saved)
}

fn to_slash(path: &Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn is_motion_file_ext(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    name.ends_with(".motion.json")
        || name.ends_with(".json")
        || name.ends_with(".ts")
        || name.ends_with(".tsx")
}

fn collect_motion_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<MotionFileEntry>,
) -> Result<(), WorkspaceError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            collect_motion_files(root, &path, out)?;
        } else if path.is_file() && is_motion_file_ext(&path) {
            let content = fs::read_to_string(&path)?;
            let relative = path
                .strip_prefix(root)
                .map(to_slash)
                .unwrap_or_else(|_| to_slash(&path));
            let updated_at = fs::metadata(&path)
                .ok()
                .and_then(|m| m.modified().ok())
                .map(|t| DateTime::<Utc>::from(t).to_rfc3339_opts(SecondsFormat::Secs, true));
            out.push(MotionFileEntry {
                relative_path: relative,
                content,
                updated_at,
            });
        }
    }
    Ok(())
}

/// Read all motion files (`motion/**/*.motion.json`, `.json`, `.ts`, `.tsx`).
pub fn read_motion_files(
    root_dir: impl AsRef<Path>,
) -> Result<Vec<MotionFileEntry>, WorkspaceError> {
    let root = root_dir.as_ref();
    let motion_dir = root.join(MOTION_DIR_NAME);
    let mut entries = Vec::new();
    if motion_dir.is_dir() {
        collect_motion_files(root, &motion_dir, &mut entries)?;
    }
    entries.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(entries)
}

/// Read and parse every `motion/**/*.motion.json` scene into a sorted map
/// keyed by project-relative path (e.g. `"motion/scene-1.motion.json"`).
pub fn read_motion_scenes(
    root_dir: impl AsRef<Path>,
) -> Result<BTreeMap<String, MotionScene>, WorkspaceError> {
    let entries = read_motion_files(root_dir)?;
    let mut scenes = BTreeMap::new();
    for entry in entries {
        if entry.relative_path.to_ascii_lowercase().ends_with(".json") {
            if let Ok(scene) = serde_json::from_str::<MotionScene>(&entry.content) {
                scenes.insert(entry.relative_path, scene);
            }
        }
    }
    Ok(scenes)
}

/// Atomically serialize and write a [`MotionScene`] to `<root>/motion/<relative_path>`.
pub fn write_motion_scene(
    root_dir: &Path,
    relative_path: &str,
    scene: &MotionScene,
) -> Result<MotionFileEntry, WorkspaceError> {
    let mut json = serde_json::to_string_pretty(scene)?;
    json.push('\n');
    write_motion_file(root_dir, relative_path, &json)
}

/// Write a motion file inside `<root>/motion/`, rejecting path traversal or symlink escape.
pub fn write_motion_file(
    root_dir: &Path,
    relative_path: &str,
    content: &str,
) -> Result<MotionFileEntry, WorkspaceError> {
    let target = resolve_motion_path(root_dir, relative_path)?;
    atomic_write(&target, content)?;

    let relative = target
        .strip_prefix(root_dir)
        .map(to_slash)
        .unwrap_or_else(|_| to_slash(&target));
    let updated_at = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);

    Ok(MotionFileEntry {
        relative_path: relative,
        content: content.to_string(),
        updated_at: Some(updated_at),
    })
}

/// Resolve a caller-supplied path strictly inside `<root>/motion/`.
pub fn resolve_motion_path(
    root_dir: &Path,
    relative_path: &str,
) -> Result<PathBuf, WorkspaceError> {
    let trimmed = relative_path.trim();
    if trimmed.is_empty() {
        return Err(WorkspaceError::PathTraversal(relative_path.to_string()));
    }
    let relative = Path::new(trimmed);
    if relative.is_absolute() {
        return Err(WorkspaceError::PathTraversal(relative_path.to_string()));
    }

    let mut parts: Vec<std::ffi::OsString> = Vec::new();
    for component in relative.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_os_string()),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(WorkspaceError::PathTraversal(relative_path.to_string()));
            }
        }
    }

    if parts
        .first()
        .is_some_and(|part| part.to_string_lossy() == MOTION_DIR_NAME)
    {
        parts.remove(0);
    }
    if parts.is_empty() {
        return Err(WorkspaceError::PathTraversal(relative_path.to_string()));
    }

    let motion_dir = root_dir.join(MOTION_DIR_NAME);
    fs::create_dir_all(&motion_dir)?;

    let target = parts
        .iter()
        .fold(motion_dir.clone(), |acc, part| acc.join(part));
    let parent = target
        .parent()
        .ok_or_else(|| WorkspaceError::InvalidPath(target.display().to_string()))?;
    fs::create_dir_all(parent)?;

    let canonical_motion = fs::canonicalize(&motion_dir)?;
    let canonical_parent = fs::canonicalize(parent)?;
    if !canonical_parent.starts_with(&canonical_motion) {
        return Err(WorkspaceError::PathTraversal(relative_path.to_string()));
    }
    if target.exists() {
        let canonical_target = fs::canonicalize(&target)?;
        if !canonical_target.starts_with(&canonical_motion) {
            return Err(WorkspaceError::PathTraversal(relative_path.to_string()));
        }
    }
    Ok(target)
}

pub fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> Result<(), WorkspaceError> {
    let parent = path
        .parent()
        .ok_or_else(|| WorkspaceError::InvalidPath(path.display().to_string()))?;
    let file_name = path
        .file_name()
        .ok_or_else(|| WorkspaceError::InvalidPath(path.display().to_string()))?;
    fs::create_dir_all(parent)?;

    let tmp_path = parent.join(format!(
        "{}.{}.tmp",
        file_name.to_string_lossy(),
        uuid::Uuid::new_v4().simple()
    ));
    {
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }

    if let Err(first_err) = fs::rename(&tmp_path, path) {
        if path.exists() && fs::remove_file(path).is_ok() {
            if let Err(second_err) = fs::rename(&tmp_path, path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(second_err.into());
            }
        } else {
            let _ = fs::remove_file(&tmp_path);
            return Err(first_err.into());
        }
    }
    Ok(())
}

pub fn atomic_write(path: &Path, content: &str) -> Result<(), WorkspaceError> {
    atomic_write_bytes(path, content.as_bytes())
}

fn ensure_no_symlink_components(
    base: &Path,
    relative_parts: &[std::ffi::OsString],
) -> Result<(), WorkspaceError> {
    let mut cursor = base.to_path_buf();
    for part in relative_parts {
        cursor.push(part);
        if let Ok(meta) = fs::symlink_metadata(&cursor) {
            if meta.file_type().is_symlink() {
                return Err(WorkspaceError::PathTraversal(cursor.display().to_string()));
            }
        }
    }
    Ok(())
}

fn ensure_ai_editor_dir(root_dir: &Path) -> Result<PathBuf, WorkspaceError> {
    let root = prepare_root(root_dir)?;
    let ai_dir = root.join(AI_EDITOR_DIR_NAME);
    if let Ok(meta) = fs::symlink_metadata(&ai_dir) {
        if meta.file_type().is_symlink() {
            return Err(WorkspaceError::PathTraversal(ai_dir.display().to_string()));
        }
    }
    fs::create_dir_all(&ai_dir)?;
    let canonical_root = fs::canonicalize(&root)?;
    let canonical_ai = fs::canonicalize(&ai_dir)?;
    if !canonical_ai.starts_with(&canonical_root) {
        return Err(WorkspaceError::PathTraversal(ai_dir.display().to_string()));
    }
    Ok(canonical_ai)
}

fn parse_safe_relative_parts(relative: &str) -> Result<Vec<std::ffi::OsString>, WorkspaceError> {
    let trimmed = relative.trim();
    if trimmed.is_empty() {
        return Err(WorkspaceError::PathTraversal(relative.to_string()));
    }
    let rel = Path::new(trimmed);
    if rel.is_absolute() {
        return Err(WorkspaceError::PathTraversal(relative.to_string()));
    }
    let mut parts: Vec<std::ffi::OsString> = Vec::new();
    for component in rel.components() {
        match component {
            Component::Normal(part) => parts.push(part.to_os_string()),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(WorkspaceError::PathTraversal(relative.to_string()));
            }
        }
    }
    if parts.is_empty() {
        return Err(WorkspaceError::PathTraversal(relative.to_string()));
    }
    Ok(parts)
}

fn resolve_existing_ai_editor_path(
    root_dir: &Path,
    relative_under_ai_editor: &str,
) -> Result<Option<PathBuf>, WorkspaceError> {
    let parts = parse_safe_relative_parts(relative_under_ai_editor)?;
    if root_dir.as_os_str().is_empty() {
        return Err(WorkspaceError::InvalidPath(
            "project root cannot be empty".to_string(),
        ));
    }
    let abs_root = if root_dir.is_absolute() {
        root_dir.to_path_buf()
    } else {
        std::env::current_dir()?.join(root_dir)
    };
    if !abs_root.is_dir() {
        return Ok(None);
    }
    let canonical_root = fs::canonicalize(&abs_root)?;
    let ai_dir = canonical_root.join(AI_EDITOR_DIR_NAME);
    match fs::symlink_metadata(&ai_dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(WorkspaceError::PathTraversal(ai_dir.display().to_string()));
            }
            if !meta.is_dir() {
                return Ok(None);
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    }
    let canonical_ai = fs::canonicalize(&ai_dir)?;
    if !canonical_ai.starts_with(&canonical_root) {
        return Err(WorkspaceError::PathTraversal(ai_dir.display().to_string()));
    }

    let mut cursor = canonical_ai.clone();
    for part in &parts {
        cursor.push(part);
        match fs::symlink_metadata(&cursor) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(WorkspaceError::PathTraversal(cursor.display().to_string()));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        }
    }
    let canonical_target = fs::canonicalize(&cursor)?;
    if !canonical_target.starts_with(&canonical_ai) {
        return Err(WorkspaceError::PathTraversal(
            relative_under_ai_editor.to_string(),
        ));
    }
    Ok(Some(canonical_target))
}

pub fn resolve_ai_editor_path(
    root_dir: &Path,
    relative_under_ai_editor: &str,
) -> Result<PathBuf, WorkspaceError> {
    let parts = parse_safe_relative_parts(relative_under_ai_editor)?;
    let canonical_ai = ensure_ai_editor_dir(root_dir)?;
    ensure_no_symlink_components(&canonical_ai, &parts)?;

    let target = parts
        .iter()
        .fold(canonical_ai.clone(), |acc, part| acc.join(part));
    let parent = target
        .parent()
        .ok_or_else(|| WorkspaceError::InvalidPath(target.display().to_string()))?;
    fs::create_dir_all(parent)?;

    let canonical_parent = fs::canonicalize(parent)?;
    if !canonical_parent.starts_with(&canonical_ai) {
        return Err(WorkspaceError::PathTraversal(
            relative_under_ai_editor.to_string(),
        ));
    }
    if target.exists() {
        let canonical_target = fs::canonicalize(&target)?;
        if !canonical_target.starts_with(&canonical_ai) {
            return Err(WorkspaceError::PathTraversal(
                relative_under_ai_editor.to_string(),
            ));
        }
    }
    Ok(target)
}

fn sanitize_id_segment(raw: &str, fallback: &str) -> String {
    let mut out = String::new();
    let mut prev_sep = false;
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
            prev_sep = false;
        } else if !prev_sep && !out.is_empty() {
            out.push('_');
            prev_sep = true;
        }
    }
    let trimmed = out.trim_matches(['_', '-']);
    if trimmed.is_empty() {
        fallback.to_string()
    } else {
        trimmed.chars().take(64).collect()
    }
}

pub fn validate_overlay_dir_path(
    project_root: &Path,
    overlay_dir: &str,
) -> Result<PathBuf, WorkspaceError> {
    if project_root.as_os_str().is_empty() {
        return Err(WorkspaceError::InvalidPath(
            "project root cannot be empty".to_string(),
        ));
    }
    let trimmed = overlay_dir.trim();
    if trimmed.is_empty() {
        return Err(WorkspaceError::InvalidPath(
            "overlay directory cannot be empty".to_string(),
        ));
    }
    let candidate = Path::new(trimmed);
    for component in candidate.components() {
        if matches!(component, Component::ParentDir) {
            return Err(WorkspaceError::PathTraversal(overlay_dir.to_string()));
        }
    }
    let abs_root = if project_root.is_absolute() {
        project_root.to_path_buf()
    } else {
        std::env::current_dir()?.join(project_root)
    };
    if !abs_root.is_dir() {
        return Err(WorkspaceError::InvalidPath(format!(
            "project root does not exist: {}",
            abs_root.display()
        )));
    }
    let canonical_root = fs::canonicalize(&abs_root)?;

    let relative_parts: Vec<std::ffi::OsString> = if candidate.is_absolute() {
        let stripped = candidate
            .strip_prefix(&canonical_root)
            .or_else(|_| candidate.strip_prefix(&abs_root))
            .map_err(|_| WorkspaceError::PathTraversal(overlay_dir.to_string()))?;
        let mut parts = Vec::new();
        for component in stripped.components() {
            match component {
                Component::Normal(p) => parts.push(p.to_os_string()),
                Component::CurDir => {}
                _ => return Err(WorkspaceError::PathTraversal(overlay_dir.to_string())),
            }
        }
        parts
    } else {
        let mut parts = Vec::new();
        for component in candidate.components() {
            match component {
                Component::Normal(p) => parts.push(p.to_os_string()),
                Component::CurDir => {}
                _ => return Err(WorkspaceError::PathTraversal(overlay_dir.to_string())),
            }
        }
        parts
    };

    if relative_parts.is_empty() {
        return Err(WorkspaceError::PathTraversal(overlay_dir.to_string()));
    }
    ensure_no_symlink_components(&canonical_root, &relative_parts)?;

    let resolved = relative_parts
        .iter()
        .fold(canonical_root.clone(), |acc, part| acc.join(part));
    if resolved.exists() {
        let canonical_resolved = fs::canonicalize(&resolved)?;
        if canonical_resolved == canonical_root || !canonical_resolved.starts_with(&canonical_root) {
            return Err(WorkspaceError::PathTraversal(overlay_dir.to_string()));
        }
        return Ok(canonical_resolved);
    }
    Ok(resolved)
}

pub fn create_export_overlay_dir(root_dir: &Path, run_id: &str) -> Result<PathBuf, WorkspaceError> {
    let safe_id = sanitize_id_segment(run_id, &format!("run_{}", uuid::Uuid::new_v4().simple()));
    let rel = format!("{EXPORT_OVERLAYS_DIR_NAME}/{safe_id}");
    let dir = resolve_ai_editor_path(root_dir, &rel)?;
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn cleanup_export_overlay_dir(
    root_dir: &Path,
    overlay_dir: &Path,
) -> Result<(), WorkspaceError> {
    if !overlay_dir.exists() {
        return Ok(());
    }
    if fs::symlink_metadata(overlay_dir)?.file_type().is_symlink() {
        return Err(WorkspaceError::PathTraversal(
            overlay_dir.display().to_string(),
        ));
    }
    let Some(canonical_overlays) =
        resolve_existing_ai_editor_path(root_dir, EXPORT_OVERLAYS_DIR_NAME)?
    else {
        return Err(WorkspaceError::PathTraversal(
            overlay_dir.display().to_string(),
        ));
    };
    let canonical_target = fs::canonicalize(overlay_dir)?;
    if canonical_target == canonical_overlays || !canonical_target.starts_with(&canonical_overlays)
    {
        return Err(WorkspaceError::PathTraversal(
            overlay_dir.display().to_string(),
        ));
    }
    fs::remove_dir_all(&canonical_target)?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChatHistoryFile {
    #[serde(default = "default_schema_version")]
    version: u32,
    #[serde(default)]
    entries: Vec<AgentHistoryEntry>,
}

fn default_schema_version() -> u32 {
    1
}

fn now_rfc3339_millis() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn clip_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

pub fn read_agent_history(root_dir: &Path) -> Result<Vec<AgentHistoryEntry>, WorkspaceError> {
    let Some(path) = resolve_existing_ai_editor_path(root_dir, CHAT_HISTORY_FILE_NAME)? else {
        return Ok(Vec::new());
    };
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let raw = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(_) => return Ok(Vec::new()),
    };
    if let Ok(envelope) = serde_json::from_str::<ChatHistoryFile>(&raw) {
        return Ok(envelope.entries);
    }
    if let Ok(entries) = serde_json::from_str::<Vec<AgentHistoryEntry>>(&raw) {
        return Ok(entries);
    }
    Ok(Vec::new())
}

pub fn append_agent_history(
    root_dir: &Path,
    mut entry: AgentHistoryEntry,
) -> Result<AgentHistoryEntry, WorkspaceError> {
    let secrets = anakot_tts::gemini_client::all_configured_secrets();
    if entry.id.trim().is_empty() {
        entry.id = format!("msg_{}", uuid::Uuid::new_v4().simple());
    }
    if entry.timestamp.trim().is_empty() {
        entry.timestamp = now_rfc3339_millis();
    }
    entry.content = clip_chars(
        &scrub_sensitive_text_with(&entry.content, &secrets),
        MAX_HISTORY_CONTENT_CHARS,
    );
    if let Some(error) = entry.error.as_deref() {
        entry.error = Some(clip_chars(
            &scrub_sensitive_text_with(error, &secrets),
            MAX_HISTORY_ERROR_CHARS,
        ));
    }

    let mut entries = read_agent_history(root_dir)?;
    if let Some(existing) = entries.iter_mut().find(|item| item.id == entry.id) {
        *existing = entry.clone();
    } else {
        entries.push(entry.clone());
    }
    if entries.len() > MAX_CHAT_HISTORY_ENTRIES {
        let drop_count = entries.len() - MAX_CHAT_HISTORY_ENTRIES;
        entries.drain(..drop_count);
    }

    let path = resolve_ai_editor_path(root_dir, CHAT_HISTORY_FILE_NAME)?;
    let envelope = ChatHistoryFile {
        version: 1,
        entries,
    };
    let mut json = serde_json::to_string_pretty(&envelope)?;
    json.push('\n');
    atomic_write(&path, &json)?;
    Ok(entry)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImageKind {
    Png,
    Jpeg,
    Webp,
    Gif,
}

impl ImageKind {
    fn from_extension(ext: &str) -> Option<Self> {
        match ext {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "webp" => Some(Self::Webp),
            "gif" => Some(Self::Gif),
            _ => None,
        }
    }

    fn from_magic_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() >= 8 && bytes.starts_with(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])
        {
            return Some(Self::Png);
        }
        if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
            return Some(Self::Jpeg);
        }
        if bytes.len() >= 6 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
            return Some(Self::Gif);
        }
        if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            return Some(Self::Webp);
        }
        None
    }

    fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Webp => "image/webp",
            Self::Gif => "image/gif",
        }
    }
}

pub fn save_chat_attachment(
    root_dir: &Path,
    file_name: &str,
    data_base64: &str,
) -> Result<ChatImageAttachment, WorkspaceError> {
    let display_name = file_name
        .rsplit(['/', '\\'])
        .next()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .ok_or_else(|| WorkspaceError::InvalidName("attachment file name cannot be empty".into()))?;

    let ext = Path::new(display_name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let expected_kind = ImageKind::from_extension(&ext).ok_or_else(|| {
        WorkspaceError::InvalidProject(format!(
            "unsupported image extension '.{ext}' (allowed: png, jpg, jpeg, webp, gif)"
        ))
    })?;

    let trimmed = data_base64.trim();
    let payload = if let Some(rest) = trimmed.strip_prefix("data:") {
        rest.split_once(',')
            .map(|(_, b64)| b64)
            .ok_or_else(|| WorkspaceError::InvalidProject("malformed data URL".into()))?
    } else {
        trimmed
    };
    if payload.len() > MAX_ATTACHMENT_BASE64_LEN {
        return Err(WorkspaceError::InvalidProject(
            "image attachment exceeds 10 MB limit".into(),
        ));
    }
    let cleaned: String = payload.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(cleaned.as_bytes())
        .map_err(|err| WorkspaceError::InvalidProject(format!("invalid base64: {err}")))?;
    if bytes.is_empty() || bytes.len() > MAX_ATTACHMENT_BYTES {
        return Err(WorkspaceError::InvalidProject(
            "invalid image attachment size".into(),
        ));
    }
    let detected = ImageKind::from_magic_bytes(&bytes)
        .ok_or_else(|| WorkspaceError::InvalidProject("unrecognized image format".into()))?;
    if detected != expected_kind {
        return Err(WorkspaceError::InvalidProject(
            "image extension does not match file header".into(),
        ));
    }

    let id = format!("att_{}", uuid::Uuid::new_v4().simple());
    let rel_under_ai = format!("{ATTACHMENTS_DIR_NAME}/{id}.{ext}");
    let target = resolve_ai_editor_path(root_dir, &rel_under_ai)?;
    atomic_write_bytes(&target, &bytes)?;

    Ok(ChatImageAttachment {
        id,
        file_name: display_name.to_string(),
        relative_path: format!("{AI_EDITOR_DIR_NAME}/{rel_under_ai}"),
        absolute_path: target.to_string_lossy().into_owned(),
        mime_type: detected.mime_type().to_string(),
        size_bytes: bytes.len() as u64,
        created_at: now_rfc3339_millis(),
    })
}

pub fn read_project_preferences(root_dir: &Path) -> Result<ProjectPreferences, WorkspaceError> {
    let Some(path) = resolve_existing_ai_editor_path(root_dir, PREFERENCES_FILE_NAME)? else {
        return Ok(ProjectPreferences::default());
    };
    let raw = match fs::read_to_string(&path) {
        Ok(content) => content,
        Err(_) => return Ok(ProjectPreferences::default()),
    };
    Ok(serde_json::from_str::<ProjectPreferences>(&raw).unwrap_or_default())
}

pub fn write_project_preferences(
    root_dir: &Path,
    mut preferences: ProjectPreferences,
) -> Result<ProjectPreferences, WorkspaceError> {
    preferences.updated_at = Some(now_rfc3339_millis());
    let path = resolve_ai_editor_path(root_dir, PREFERENCES_FILE_NAME)?;
    let mut json = serde_json::to_string_pretty(&preferences)?;
    json.push('\n');
    atomic_write(&path, &json)?;
    Ok(preferences)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LearnedRegistryFile {
    #[serde(default = "default_schema_version")]
    version: u32,
    #[serde(default)]
    entries: Vec<LearnedSkillEntry>,
}

pub fn read_active_learned_skills(root_dir: &Path) -> Result<Vec<LearnedSkillEntry>, WorkspaceError> {
    let Some(registry_path) = resolve_existing_ai_editor_path(
        root_dir,
        &format!("skills/learned/{LEARNED_SKILLS_REGISTRY_FILE_NAME}"),
    )?
    else {
        return Ok(Vec::new());
    };
    let raw = match fs::read_to_string(&registry_path) {
        Ok(content) => content,
        Err(_) => return Ok(Vec::new()),
    };
    let entries = serde_json::from_str::<LearnedRegistryFile>(&raw)
        .map(|reg| reg.entries)
        .or_else(|_| serde_json::from_str::<Vec<LearnedSkillEntry>>(&raw))
        .unwrap_or_default();
    Ok(entries)
}

pub fn list_learned_skill_proposals(
    root_dir: &Path,
) -> Result<Vec<LearnedSkillProposal>, WorkspaceError> {
    let Some(pending_dir) = resolve_existing_ai_editor_path(root_dir, "skills/learned/pending")?
    else {
        return Ok(Vec::new());
    };
    if !pending_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    for dir_entry in fs::read_dir(&pending_dir)?.flatten() {
        let path = dir_entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > MAX_PROPOSAL_FILE_BYTES
        {
            continue;
        }
        if !path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            continue;
        }
        let Ok(raw) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(mut proposal) = serde_json::from_str::<LearnedSkillProposal>(&raw) else {
            continue;
        };
        if proposal.title.trim().is_empty() {
            continue;
        }
        if proposal.id.trim().is_empty() {
            proposal.id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("proposal")
                .to_string();
        }
        if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
            proposal.proposal_path = Some(format!("{LEARNED_SKILLS_PENDING_REL_DIR}/{name}"));
        }
        items.push(proposal);
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_core::create_demo_project;

    #[test]
    fn create_open_save_and_motion_scene_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let created = create_project(tmp.path(), "Native Studio").unwrap();
        assert_eq!(created.tracks.len(), 4);

        let demo = create_demo_project();
        let (scene_rel, scene) = demo.motion_scenes.into_iter().next().unwrap();
        write_motion_scene(tmp.path(), &scene_rel, &scene).unwrap();

        let scenes = read_motion_scenes(tmp.path()).unwrap();
        assert_eq!(scenes.len(), 1);
        assert_eq!(scenes[&scene_rel], scene);

        let reopened = open_project(tmp.path()).unwrap();
        assert_eq!(reopened.name, "Native Studio");

        // Traversal is rejected.
        assert!(write_motion_file(tmp.path(), "../escape.motion.json", "{}").is_err());
    }

    #[test]
    fn project_lifecycle_save_as_copies_motion_and_local_assets_preserves_external_refs_and_rejects_self_subdir()
    {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src-proj");
        let dest = tmp.path().join("dest-proj");
        let ext_dir = tmp.path().join("external");
        fs::create_dir_all(&ext_dir).unwrap();
        let ext_media = ext_dir.join("external.mp4");
        fs::write(&ext_media, b"external bytes").unwrap();

        let mut manifest = create_project(&src, "Source Edit").unwrap();
        fs::write(src.join("assets/video/local.mp4"), b"local bytes").unwrap();

        let demo = create_demo_project();
        let mut iter = demo.motion_scenes.into_iter();
        let (disk_rel, disk_scene) = iter.next().unwrap();
        write_motion_scene(&src, &disk_rel, &disk_scene).unwrap();
        let inmem_scene = disk_scene.clone();
        let mut in_memory = BTreeMap::new();
        in_memory.insert("motion/inmem.motion.json".to_string(), inmem_scene);

        let mut local_clip = anakot_core::Clip::new(
            "c-local",
            "track-v1",
            TrackKind::Video,
            "Local",
            0.0,
            2.0,
        );
        local_clip.source_path = Some("assets/video/local.mp4".to_string());
        let mut ext_clip = anakot_core::Clip::new(
            "c-ext",
            "track-v1",
            TrackKind::Video,
            "External",
            2.0,
            2.0,
        );
        ext_clip.source_path = Some(ext_media.to_string_lossy().into_owned());
        manifest.clips.push(local_clip);
        manifest.clips.push(ext_clip);

        // Reject saving into a nested subfolder inside source.
        assert!(matches!(
            save_project_as(src.join("nested"), Some(&src), &manifest, &in_memory),
            Err(WorkspaceError::InvalidPath(_))
        ));

        let saved = save_project_as(&dest, Some(&src), &manifest, &in_memory).unwrap();
        assert_eq!(PathBuf::from(&saved.root_dir), fs::canonicalize(&dest).unwrap());
        assert!(dest.join("project.json").is_file());
        assert!(dest.join(&disk_rel).is_file());
        assert!(dest.join("motion/inmem.motion.json").is_file());
        assert!(dest.join("assets/video/local.mp4").is_file());
        assert!(dest.join(".ai-editor/AGENT_GUIDE.md").is_file());
        assert!(!dest.join("assets/video/external.mp4").exists());
        assert!(!dest.join("assets/external.mp4").exists());

        let reopened = open_project(&dest).unwrap();
        let ext_reopened = reopened.clips.iter().find(|c| c.id == "c-ext").unwrap();
        assert_eq!(
            ext_reopened.source_path.as_deref(),
            Some(ext_media.to_string_lossy().as_ref())
        );
    }
}
