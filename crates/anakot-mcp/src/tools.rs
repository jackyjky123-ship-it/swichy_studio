//! MCP tool definitions and execution for Anakot Studio (23 tools covering
//! live studio bridge operations, vector scene command dispatch, and standalone disk-backed editing).

use crate::bridge::{
    LiveBridgeClient, LiveBridgeCommand, LiveProjectPayload, StudioControlAction, StudioLiveStatus,
};
use crate::protocol::{McpToolDef, ToolCallResult};
use anakot_agents::skill::SKILL_FILES;
use anakot_core::{
    add_audio_modifier, add_visual_modifier, audio_modifier_catalog, delete_clips,
    dispatch_command, duplicate_clips, list_commands, move_clips, normalize_manifest,
    remove_audio_modifier, remove_visual_modifier, ripple_delete, ripple_trim_to_playhead,
    split_at_playhead, toggle_audio_modifier, toggle_visual_modifier, trim_clip,
    update_audio_modifier_param, update_visual_modifier_param, visual_modifier_catalog,
    AudioModifierEffect, BackgroundStripData, BlendMode, Clip, ClipTransform, CollisionMode,
    ColorManagementSettings, CommandCategory, CommandServices, Marker, ModifierParamValue,
    MotionScene, NoopLayoutRunner, NoopTextMeasure, PaintStripData, PreviewRange, ProjectManifest,
    RippleTrimSide, SceneSelection, ShapeStripData, StripType, TextStripData, Track, TrackKind,
    Transition, TrimEdge, TtsModelId, TtsSynthesizeRequest, TtsVoiceName, VectorNodeId,
    VisualModifierEffect,
};
use anakot_export::ffmpeg::export_video_blocking;
use anakot_export::ExportRequest;
use anakot_media::import_media_files;
use anakot_project::workspace;
use anakot_tts::gemini_client::is_api_key_configured;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentProjectEntry {
    pub name: String,
    pub path: PathBuf,
    #[serde(default)]
    pub last_opened: String,
}

pub fn load_recent_projects(config_dir: &Path) -> Vec<RecentProjectEntry> {
    let path = config_dir.join("recent_projects.json");
    let Ok(bytes) = fs::read(path) else {
        return Vec::new();
    };
    serde_json::from_slice::<Vec<RecentProjectEntry>>(&bytes).unwrap_or_default()
}

pub fn default_projects_root() -> PathBuf {
    if let Ok(dir) = std::env::var("ANAKOT_PROJECTS_DIR") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    dirs::video_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("Anakot Projects")
}

pub struct ProjectContext {
    pub manifest: ProjectManifest,
    pub motion_scenes: BTreeMap<String, MotionScene>,
    pub project_root: Option<PathBuf>,
    pub live_client: Option<LiveBridgeClient>,
}

fn canonical_eq(a: &Path, b: &Path) -> bool {
    let ca = fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    ca == cb
}

fn resolve_live_status(config_dir: &Path) -> Option<(LiveBridgeClient, StudioLiveStatus)> {
    let client = LiveBridgeClient::connect_from_config_dir(config_dir)?;
    let val = client.call(LiveBridgeCommand::GetStudioStatus).ok()?;
    let status: StudioLiveStatus = serde_json::from_value(val).ok()?;
    Some((client, status))
}

pub fn notify_live_activity(config_dir: &Path, tool_name: &str) {
    if let Some(client) = LiveBridgeClient::connect_from_config_dir(config_dir) {
        let _ = client.call(LiveBridgeCommand::NotifyActivity {
            tool_name: tool_name.to_string(),
        });
    }
}

pub fn load_project_context(
    config_dir: &Path,
    explicit_project_root: Option<&Path>,
    active_project_root: Option<&Path>,
) -> Result<ProjectContext, String> {
    let live = resolve_live_status(config_dir);

    // 1. Live GUI bridge when no explicit root overrides it and GUI is inside a project.
    if explicit_project_root.is_none() {
        if let Some((ref client, ref status)) = live {
            if !status.welcome_active {
                let raw = client.call(LiveBridgeCommand::GetProject)?;
                let payload: LiveProjectPayload =
                    serde_json::from_value(raw).map_err(|e| format!("Invalid live project payload: {e}"))?;
                return Ok(ProjectContext {
                    manifest: payload.manifest,
                    motion_scenes: payload.motion_scenes,
                    project_root: payload.project_root.map(PathBuf::from),
                    live_client: Some(client.clone()),
                });
            }
        }
    }

    // 2. Explicit or session-active project root on disk.
    let disk_root = explicit_project_root
        .or(active_project_root)
        .map(Path::to_path_buf)
        .or_else(|| {
            // 3. Most recent existing project from recent_projects.json.
            load_recent_projects(config_dir)
                .into_iter()
                .map(|r| r.path)
                .find(|p| p.join("project.json").is_file())
        })
        .ok_or_else(|| {
            "No active Anakot project found. Open a project in Anakot Studio or call `anakot_create_project` / `anakot_open_project`.".to_string()
        })?;

    // If live GUI is open to the exact same canonical project root, route mutations through it.
    let matching_live = live.and_then(|(client, status)| {
        let live_root = status.project_root.as_deref()?;
        if !status.welcome_active && canonical_eq(Path::new(live_root), &disk_root) {
            Some(client)
        } else {
            None
        }
    });

    if let Some(client) = matching_live {
        if let Ok(raw) = client.call(LiveBridgeCommand::GetProject) {
            if let Ok(payload) = serde_json::from_value::<LiveProjectPayload>(raw) {
                return Ok(ProjectContext {
                    manifest: payload.manifest,
                    motion_scenes: payload.motion_scenes,
                    project_root: payload
                        .project_root
                        .map(PathBuf::from)
                        .or(Some(disk_root)),
                    live_client: Some(client),
                });
            }
        }
    }

    let manifest = workspace::open_project(&disk_root)
        .map_err(|e| format!("Failed to open project `{}`: {e}", disk_root.display()))?;
    let motion_scenes = workspace::read_motion_scenes(&disk_root).unwrap_or_default();
    Ok(ProjectContext {
        manifest,
        motion_scenes,
        project_root: Some(disk_root),
        live_client: None,
    })
}

fn commit_context_manifest(
    ctx: &ProjectContext,
    mut next: ProjectManifest,
    toast: Option<String>,
    pulse_clip_ids: Vec<String>,
    focus_time_sec: Option<f64>,
    focus_label: Option<String>,
) -> Result<ProjectManifest, String> {
    normalize_manifest(&mut next);
    if let Some(client) = &ctx.live_client {
        client.call(LiveBridgeCommand::CommitManifest {
            manifest: next.clone(),
            toast,
            pulse_clip_ids,
            focus_time_sec,
            focus_label,
        })?;
        return Ok(next);
    }
    if let Some(root) = &ctx.project_root {
        next.root_dir = root.to_string_lossy().into_owned();
        workspace::save_project(&next).map_err(|e| format!("Failed to save project.json: {e}"))?;
        return Ok(next);
    }
    Err("Project has no disk root and live studio is not connected".to_string())
}

fn summarize_manifest(manifest: &ProjectManifest, motion_scenes: &BTreeMap<String, MotionScene>) -> Value {
    json!({
        "name": manifest.name,
        "id": manifest.id,
        "rootDir": manifest.root_dir,
        "width": manifest.width,
        "height": manifest.height,
        "fps": manifest.fps,
        "durationSec": manifest.duration_sec(),
        "trackCount": manifest.tracks.len(),
        "clipCount": manifest.clips.len(),
        "motionSceneCount": motion_scenes.len(),
        "motionScenePaths": motion_scenes.keys().cloned().collect::<Vec<_>>(),
    })
}

fn req_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Missing required string argument `{key}`"))
}

fn req_f64(args: &Value, key: &str) -> Result<f64, String> {
    args.get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("Missing required finite number argument `{key}`"))
}

fn opt_f64(args: &Value, key: &str) -> Option<f64> {
    args.get(key).and_then(Value::as_f64).filter(|v| v.is_finite())
}

fn opt_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty())
}

fn parse_track_kind(raw: &str) -> Result<TrackKind, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "video" | "a_cut" | "b_cut" | "motion_gfx" => Ok(TrackKind::Video),
        "audio" | "voice" | "sound" => Ok(TrackKind::Audio),
        "caption" | "text" | "subtitle" => Ok(TrackKind::Caption),
        "comment" | "note" => Ok(TrackKind::Comment),
        other => Err(format!("Unknown track kind `{other}` (use video, audio, caption, or comment)")),
    }
}

fn parse_collision_mode(raw: Option<&str>) -> CollisionMode {
    match raw.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("overwrite") => CollisionMode::Overwrite,
        Some("new_track") | Some("newtrack") => CollisionMode::NewTrack,
        _ => CollisionMode::Block,
    }
}

fn sanitize_folder_name(name: &str) -> String {
    let cleaned: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.').trim();
    if trimmed.is_empty() {
        "Untitled Project".to_string()
    } else {
        trimmed.chars().take(80).collect()
    }
}

fn list_project_assets(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let assets_dir = root.join("assets");
    if !assets_dir.is_dir() {
        return out;
    }
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        if let Ok(entries) = fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(base, &path, out);
                } else if path.is_file() {
                    if let Ok(rel) = path.strip_prefix(base) {
                        out.push(rel.to_string_lossy().replace('\\', "/"));
                    }
                }
            }
        }
    }
    walk(root, &assets_dir, &mut out);
    out.sort();
    out
}

fn parse_tts_model(raw: Option<&str>) -> TtsModelId {
    match raw.map(|s| s.to_ascii_lowercase()).as_deref() {
        Some("gemini-3.8-flash-tts") | Some("flash") => TtsModelId::Gemini38FlashTts,
        _ => TtsModelId::Gemini38FlashLiteTts,
    }
}

fn parse_tts_voice(raw: Option<&str>) -> TtsVoiceName {
    raw.and_then(|s| serde_json::from_value::<TtsVoiceName>(Value::String(s.to_string())).ok())
        .unwrap_or(TtsVoiceName::Kore)
}

pub fn all_tool_definitions() -> Vec<McpToolDef> {
    vec![
        McpToolDef {
            name: "anakot_get_studio_status".into(),
            description: "Inspect live Anakot Studio status (connection, active project, playhead, selection, Follow-AI, TTS availability, and recent projects).".into(),
            input_schema: json!({ "type": "object", "properties": {} }),
        },
        McpToolDef {
            name: "anakot_list_recent_projects".into(),
            description: "List recent Anakot Studio projects and the default projects directory.".into(),
            input_schema: json!({ "type": "object", "properties": {} }),
        },
        McpToolDef {
            name: "anakot_create_project".into(),
            description: "Create a new Anakot project folder and open it in the live studio if connected.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["name"],
                "properties": {
                    "name": { "type": "string", "description": "Project display name." },
                    "directory": { "type": "string", "description": "Optional target directory path. Defaults to ~/Videos/Anakot Projects/<name>." },
                    "width": { "type": "integer", "minimum": 2, "description": "Canvas width (default 1920)." },
                    "height": { "type": "integer", "minimum": 2, "description": "Canvas height (default 1080)." },
                    "fps": { "type": "number", "minimum": 1, "description": "Timeline FPS (default 30)." }
                }
            }),
        },
        McpToolDef {
            name: "anakot_open_project".into(),
            description: "Open an existing Anakot project directory and switch the live studio to it if connected.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["project_root"],
                "properties": {
                    "project_root": { "type": "string", "description": "Path to folder containing project.json." }
                }
            }),
        },
        McpToolDef {
            name: "anakot_get_project".into(),
            description: "Return the full active project manifest, motion scene list, imported assets, and summary.".into(),
            input_schema: json!({ "type": "object", "properties": {} }),
        },
        McpToolDef {
            name: "anakot_update_project_settings".into(),
            description: "Update project canvas name, width, height, fps, color_management, or preview_range.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string" },
                    "width": { "type": "integer", "minimum": 2 },
                    "height": { "type": "integer", "minimum": 2 },
                    "fps": { "type": "number", "minimum": 1 },
                    "color_management": { "type": "object" },
                    "preview_range": { "type": "object" },
                    "default_font_family": { "type": "string" }
                }
            }),
        },
        McpToolDef {
            name: "anakot_add_track".into(),
            description: "Add a new timeline track (video, audio, caption, or comment).".into(),
            input_schema: json!({
                "type": "object",
                "required": ["kind"],
                "properties": {
                    "kind": { "type": "string", "enum": ["video", "audio", "caption", "comment"] },
                    "name": { "type": "string" }
                }
            }),
        },
        McpToolDef {
            name: "anakot_update_track".into(),
            description: "Update an existing track's name, muted, hidden, or locked state.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["track_id"],
                "properties": {
                    "track_id": { "type": "string" },
                    "name": { "type": "string" },
                    "muted": { "type": "boolean" },
                    "hidden": { "type": "boolean" },
                    "locked": { "type": "boolean" }
                }
            }),
        },
        McpToolDef {
            name: "anakot_add_clip".into(),
            description: "Add a clip to a track (video, audio, image, text, shape, paint, procedural background, or declarative motion scene).".into(),
            input_schema: json!({
                "type": "object",
                "required": ["track_id", "name", "timeline_start", "duration"],
                "properties": {
                    "id": { "type": "string" },
                    "track_id": { "type": "string" },
                    "name": { "type": "string" },
                    "timeline_start": { "type": "number", "minimum": 0 },
                    "duration": { "type": "number", "minimum": 0.05 },
                    "strip_type": { "type": "string" },
                    "motion_scene": { "type": "string" },
                    "source_path": { "type": "string" },
                    "source_in": { "type": "number", "minimum": 0 },
                    "volume": { "type": "number", "minimum": 0 },
                    "blend_mode": { "type": "string" },
                    "text": { "type": "object" },
                    "shape": { "type": "object" },
                    "paint": { "type": "object" },
                    "background": { "type": "object" },
                    "transform": { "type": "object" },
                    "intro_transition": { "type": "object" },
                    "outro_transition": { "type": "object" },
                    "keyframes": { "type": "object" },
                    "color_keyframes": { "type": "object" },
                    "step_keyframes": { "type": "object" }
                }
            }),
        },
        McpToolDef {
            name: "anakot_update_clip".into(),
            description: "Update properties of an existing clip (timing, transform, text, shape, paint, background, transitions, volume, pan, fades, blend_mode, keyframes, color_keyframes, step_keyframes, etc.).".into(),
            input_schema: json!({
                "type": "object",
                "required": ["clip_id"],
                "properties": {
                    "clip_id": { "type": "string" },
                    "name": { "type": "string" },
                    "track_id": { "type": "string" },
                    "timeline_start": { "type": "number", "minimum": 0 },
                    "duration": { "type": "number", "minimum": 0.05 },
                    "source_in": { "type": "number", "minimum": 0 },
                    "volume": { "type": "number", "minimum": 0 },
                    "pan": { "type": "number" },
                    "fade_in": { "type": "number", "minimum": 0 },
                    "fade_out": { "type": "number", "minimum": 0 },
                    "muted": { "type": "boolean" },
                    "locked": { "type": "boolean" },
                    "blend_mode": { "type": "string" },
                    "motion_scene": { "type": "string" },
                    "transform": { "type": "object" },
                    "text": { "type": "object" },
                    "shape": { "type": "object" },
                    "paint": { "type": "object" },
                    "background": { "type": "object" },
                    "intro_transition": { "type": "object" },
                    "outro_transition": { "type": "object" },
                    "keyframes": { "type": "object" },
                    "color_keyframes": { "type": "object" },
                    "step_keyframes": { "type": "object" }
                }
            }),
        },
        McpToolDef {
            name: "anakot_edit_timeline".into(),
            description: "Perform timeline edit operations: move, trim, split, delete, ripple_delete, duplicate, or ripple_trim.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": ["move", "trim", "split", "delete", "ripple_delete", "duplicate", "ripple_trim"] },
                    "clip_id": { "type": "string" },
                    "clip_ids": { "type": "array", "items": { "type": "string" } },
                    "delta_sec": { "type": "number" },
                    "target_track_id": { "type": "string" },
                    "collision_mode": { "type": "string", "enum": ["block", "overwrite", "new_track"] },
                    "edge": { "type": "string", "enum": ["start", "end"] },
                    "new_time_sec": { "type": "number" },
                    "time_sec": { "type": "number" },
                    "side": { "type": "string", "enum": ["start", "end"] }
                }
            }),
        },
        McpToolDef {
            name: "anakot_manage_modifiers".into(),
            description: "List the visual/audio modifier catalog or add, remove, toggle, or update a parameter on a clip's modifiers.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["catalog", "add_visual", "add_audio", "remove_visual", "remove_audio", "toggle_visual", "toggle_audio", "set_visual_param", "set_audio_param"] },
                    "clip_id": { "type": "string" },
                    "effect_key": { "type": "string" },
                    "mod_id": { "type": "string" },
                    "param_key": { "type": "string" },
                    "value": {}
                }
            }),
        },
        McpToolDef {
            name: "anakot_manage_markers".into(),
            description: "List, add, update, or remove timeline markers.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["list", "add", "update", "remove"] },
                    "id": { "type": "string" },
                    "name": { "type": "string" },
                    "time": { "type": "number", "minimum": 0 },
                    "color": { "type": "string" }
                }
            }),
        },
        McpToolDef {
            name: "anakot_list_motion_scenes".into(),
            description: "List all declarative JSON Motion Scenes (`motion/*.motion.json`) in the active project.".into(),
            input_schema: json!({ "type": "object", "properties": {} }),
        },
        McpToolDef {
            name: "anakot_get_motion_scene".into(),
            description: "Read the full JSON definition of a motion scene by relative path.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["relative_path"],
                "properties": {
                    "relative_path": { "type": "string" }
                }
            }),
        },
        McpToolDef {
            name: "anakot_upsert_motion_scene".into(),
            description: "Validate and write a declarative JSON MotionScene (`motion/<name>.motion.json`), optionally placing or updating its clip on the timeline in one atomic commit for live Follow-AI preview.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["relative_path", "scene"],
                "properties": {
                    "relative_path": { "type": "string", "description": "Path under motion/, e.g. motion/scene-1.motion.json" },
                    "scene": { "type": "object", "description": "Valid Anakot MotionScene JSON object." },
                    "place_on_track_id": { "type": "string", "description": "Optional video track id to add/update a clip pointing to this scene." },
                    "timeline_start": { "type": "number", "minimum": 0 },
                    "clip_id": { "type": "string" },
                    "clip_name": { "type": "string" },
                    "intro_transition": { "type": "object" },
                    "outro_transition": { "type": "object" }
                }
            }),
        },
        McpToolDef {
            name: "anakot_import_media".into(),
            description: "Import a local video/audio/image file into the project assets folder, probe with ffprobe, extract waveform peaks, and optionally add a clip to the timeline.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["source_path"],
                "properties": {
                    "source_path": { "type": "string" },
                    "kind": { "type": "string", "enum": ["video", "audio", "caption", "comment"] },
                    "add_to_track_id": { "type": "string" },
                    "timeline_start": { "type": "number", "minimum": 0 }
                }
            }),
        },
        McpToolDef {
            name: "anakot_generate_tts".into(),
            description: "Generate zero-leak Gemini TTS voiceover audio into the project cache and optionally place it onto an audio track.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["text"],
                "properties": {
                    "text": { "type": "string" },
                    "model": { "type": "string", "description": "gemini-3.8-flash-lite-tts (default) or gemini-3.8-flash-tts" },
                    "voice": { "type": "string", "description": "Gemini TTS preset voice name (default Kore)." },
                    "style_prompt": { "type": "string" },
                    "add_to_track_id": { "type": "string" },
                    "timeline_start": { "type": "number", "minimum": 0 },
                    "clip_name": { "type": "string" }
                }
            }),
        },
        McpToolDef {
            name: "anakot_export_video".into(),
            description: "Export the active timeline to an MP4 file using FFmpeg.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["output_path"],
                "properties": {
                    "output_path": { "type": "string" },
                    "crf": { "type": "integer", "minimum": 0, "maximum": 51 },
                    "width": { "type": "integer", "minimum": 2 },
                    "height": { "type": "integer", "minimum": 2 },
                    "fps": { "type": "number", "minimum": 1 }
                }
            }),
        },
        McpToolDef {
            name: "anakot_control_studio".into(),
            description: "Control the live Anakot Studio desktop window (seek, play, pause, select_clips, set_follow_ai, undo, redo, toast).".into(),
            input_schema: json!({
                "type": "object",
                "required": ["action"],
                "properties": {
                    "action": { "type": "string", "enum": ["seek", "play", "pause", "select_clips", "set_follow_ai", "undo", "redo", "toast"] },
                    "time_sec": { "type": "number", "minimum": 0 },
                    "clip_ids": { "type": "array", "items": { "type": "string" } },
                    "enabled": { "type": "boolean" },
                    "message": { "type": "string" }
                }
            }),
        },
        McpToolDef {
            name: "anakot_get_editing_guide".into(),
            description: "Read Anakot Native editing skill documentation and MotionScene recipes.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "topic": {
                        "type": "string",
                        "enum": ["overview", "motion-graphics", "sequencer-and-effects", "footage-editing", "keyframes", "templates-and-export", "voiceover-tts", "learned-skills", "troubleshooting"]
                    }
                }
            }),
        },
        McpToolDef {
            name: "anakot_list_commands".into(),
            description: "List all registered vector scene commands from `anakot_core::commands` with optional category filtering.".into(),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "category": {
                        "type": "string",
                        "enum": ["node", "shape", "vector", "paint", "stroke", "text", "effect", "layout"],
                        "description": "Optional command category filter."
                    }
                }
            }),
        },
        McpToolDef {
            name: "anakot_execute_command".into(),
            description: "Execute a registered `anakot_core::commands` command by ID against the live studio bridge or standalone disk project.".into(),
            input_schema: json!({
                "type": "object",
                "required": ["id"],
                "properties": {
                    "id": { "type": "string", "description": "Command ID, e.g. node.create, shape.set_corners, paint.add_fill." },
                    "params": { "type": "object", "description": "Command-specific JSON parameter object (defaults to {})." },
                    "selection": {
                        "type": "array",
                        "items": { "type": "integer", "minimum": 1 },
                        "description": "Optional initial vector node ID selection for headless dispatch."
                    }
                }
            }),
        },
    ]
}

pub fn execute_tool(
    config_dir: &Path,
    explicit_project_root: Option<&Path>,
    active_project_root: &mut Option<PathBuf>,
    name: &str,
    args: &Value,
) -> ToolCallResult {
    if name != "anakot_get_studio_status" && name != "anakot_list_recent_projects" {
        notify_live_activity(config_dir, name);
    }

    match execute_tool_inner(config_dir, explicit_project_root, active_project_root, name, args) {
        Ok(result) => result,
        Err(err) => ToolCallResult::error(err),
    }
}

fn execute_tool_inner(
    config_dir: &Path,
    explicit_project_root: Option<&Path>,
    active_project_root: &mut Option<PathBuf>,
    name: &str,
    args: &Value,
) -> Result<ToolCallResult, String> {
    match name {
        "anakot_get_studio_status" => {
            let live = resolve_live_status(config_dir);
            let recent = load_recent_projects(config_dir);
            let payload = match live {
                Some((_client, status)) => json!({
                    "liveStudioConnected": true,
                    "studio": status,
                    "ttsConfigured": is_api_key_configured(),
                    "explicitProjectRoot": explicit_project_root.map(|p| p.to_string_lossy().into_owned()),
                    "recentProjectCount": recent.len(),
                }),
                None => json!({
                    "liveStudioConnected": false,
                    "mode": "standalone_disk",
                    "ttsConfigured": is_api_key_configured(),
                    "explicitProjectRoot": explicit_project_root.map(|p| p.to_string_lossy().into_owned()),
                    "activeProjectRoot": active_project_root.as_ref().map(|p| p.to_string_lossy().into_owned()),
                    "recentProjectCount": recent.len(),
                }),
            };
            Ok(ToolCallResult::json(payload))
        }

        "anakot_list_recent_projects" => {
            let recent = load_recent_projects(config_dir);
            Ok(ToolCallResult::json(json!({
                "defaultProjectsRoot": default_projects_root().to_string_lossy().into_owned(),
                "recentProjects": recent,
            })))
        }

        "anakot_create_project" => {
            let proj_name = req_str(args, "name")?;
            let folder_name = sanitize_folder_name(proj_name);
            let target_dir = if let Some(dir) = opt_str(args, "directory") {
                PathBuf::from(dir)
            } else {
                let parent = default_projects_root();
                fs::create_dir_all(&parent).map_err(|e| e.to_string())?;
                let mut chosen = parent.join(&folder_name);
                if chosen.exists() {
                    for idx in 2..=9999 {
                        let candidate = parent.join(format!("{folder_name} {idx}"));
                        if !candidate.exists() {
                            chosen = candidate;
                            break;
                        }
                    }
                }
                chosen
            };

            let mut manifest = workspace::create_project(&target_dir, proj_name)
                .map_err(|e| format!("Failed to create project: {e}"))?;
            let mut changed = false;
            if let Some(w) = args.get("width").and_then(Value::as_u64) {
                manifest.width = w.max(2) as u32;
                changed = true;
            }
            if let Some(h) = args.get("height").and_then(Value::as_u64) {
                manifest.height = h.max(2) as u32;
                changed = true;
            }
            if let Some(fps) = opt_f64(args, "fps") {
                manifest.fps = fps.max(1.0);
                changed = true;
            }
            if changed {
                workspace::save_project(&manifest).map_err(|e| e.to_string())?;
            }

            let canonical = fs::canonicalize(&target_dir).unwrap_or(target_dir);
            *active_project_root = Some(canonical.clone());

            let mut opened_in_live = false;
            if let Some(client) = LiveBridgeClient::connect_from_config_dir(config_dir) {
                if client
                    .call(LiveBridgeCommand::OpenProject {
                        project_root: canonical.to_string_lossy().into_owned(),
                    })
                    .is_ok()
                {
                    opened_in_live = true;
                }
            }

            Ok(ToolCallResult::json(json!({
                "created": true,
                "projectRoot": canonical.to_string_lossy().into_owned(),
                "openedInLiveStudio": opened_in_live,
                "manifest": manifest,
            })))
        }

        "anakot_open_project" => {
            let root = PathBuf::from(req_str(args, "project_root")?);
            let manifest = workspace::open_project(&root)
                .map_err(|e| format!("Failed to open project `{}`: {e}", root.display()))?;
            let canonical = fs::canonicalize(&root).unwrap_or(root);
            *active_project_root = Some(canonical.clone());

            let mut opened_in_live = false;
            if let Some(client) = LiveBridgeClient::connect_from_config_dir(config_dir) {
                if client
                    .call(LiveBridgeCommand::OpenProject {
                        project_root: canonical.to_string_lossy().into_owned(),
                    })
                    .is_ok()
                {
                    opened_in_live = true;
                }
            }

            Ok(ToolCallResult::json(json!({
                "opened": true,
                "projectRoot": canonical.to_string_lossy().into_owned(),
                "openedInLiveStudio": opened_in_live,
                "summary": summarize_manifest(&manifest, &workspace::read_motion_scenes(&canonical).unwrap_or_default()),
            })))
        }

        "anakot_get_project" => {
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let assets = ctx
                .project_root
                .as_deref()
                .map(list_project_assets)
                .unwrap_or_default();
            Ok(ToolCallResult::json(json!({
                "liveStudioConnected": ctx.live_client.is_some(),
                "summary": summarize_manifest(&ctx.manifest, &ctx.motion_scenes),
                "assets": assets,
                "manifest": ctx.manifest,
            })))
        }

        "anakot_update_project_settings" => {
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let mut next = ctx.manifest.clone();
            if let Some(n) = opt_str(args, "name") {
                next.name = n.to_string();
            }
            if let Some(w) = args.get("width").and_then(Value::as_u64) {
                next.width = w.max(2) as u32;
            }
            if let Some(h) = args.get("height").and_then(Value::as_u64) {
                next.height = h.max(2) as u32;
            }
            if let Some(fps) = opt_f64(args, "fps") {
                next.fps = fps.max(1.0);
            }
            if let Some(cm) = args.get("color_management").filter(|v| !v.is_null()) {
                next.color_management = Some(
                    serde_json::from_value::<ColorManagementSettings>(cm.clone())
                        .map_err(|e| format!("Invalid color_management: {e}"))?,
                );
            }
            if let Some(pr) = args.get("preview_range").filter(|v| !v.is_null()) {
                next.preview_range = Some(
                    serde_json::from_value::<PreviewRange>(pr.clone())
                        .map_err(|e| format!("Invalid preview_range: {e}"))?,
                );
            }
            if let Some(font) = opt_str(args, "default_font_family") {
                next.default_font_family = Some(font.to_string());
            }
            let saved = commit_context_manifest(
                &ctx,
                next,
                Some("Project settings updated via MCP".into()),
                vec![],
                None,
                None,
            )?;
            Ok(ToolCallResult::json(json!({
                "updated": true,
                "summary": summarize_manifest(&saved, &ctx.motion_scenes),
            })))
        }

        "anakot_add_track" => {
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let kind = parse_track_kind(req_str(args, "kind")?)?;
            let mut next = ctx.manifest.clone();
            let prefix = match kind {
                TrackKind::Video => "V",
                TrackKind::Audio => "A",
                TrackKind::Caption => "T",
                TrackKind::Comment => "C",
            };
            let existing_ids: std::collections::HashSet<&str> =
                next.tracks.iter().map(|t| t.id.as_str()).collect();
            let mut idx = next.tracks.iter().filter(|t| t.kind == kind).count() + 1;
            let track_id = loop {
                let candidate = format!("track-{}-{idx}", prefix.to_ascii_lowercase());
                if !existing_ids.contains(candidate.as_str()) {
                    break candidate;
                }
                idx += 1;
            };
            let track_name = opt_str(args, "name")
                .map(str::to_string)
                .unwrap_or_else(|| format!("{prefix}{idx}"));
            let max_order = next.tracks.iter().map(|t| t.order).max().unwrap_or(-1);
            let min_order = next.tracks.iter().map(|t| t.order).min().unwrap_or(0);
            let order = if kind == TrackKind::Audio || kind == TrackKind::Comment {
                max_order + 1
            } else {
                min_order - 1
            };
            let max_ch = next.tracks.iter().filter_map(|t| t.channel).max().unwrap_or(0);
            let track = Track {
                id: track_id.clone(),
                kind,
                name: track_name.clone(),
                muted: false,
                hidden: false,
                locked: false,
                order,
                channel: Some(max_ch + 1),
            };
            next.tracks.push(track.clone());
            commit_context_manifest(
                &ctx,
                next,
                Some(format!("Added track {track_name} via MCP")),
                vec![],
                None,
                None,
            )?;
            Ok(ToolCallResult::json(json!({ "added": true, "track": track })))
        }

        "anakot_update_track" => {
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let track_id = req_str(args, "track_id")?;
            let mut next = ctx.manifest.clone();
            let track = next
                .tracks
                .iter_mut()
                .find(|t| t.id == track_id)
                .ok_or_else(|| format!("Track `{track_id}` not found"))?;
            if let Some(n) = opt_str(args, "name") {
                track.name = n.to_string();
            }
            if let Some(m) = args.get("muted").and_then(Value::as_bool) {
                track.muted = m;
            }
            if let Some(h) = args.get("hidden").and_then(Value::as_bool) {
                track.hidden = h;
            }
            if let Some(l) = args.get("locked").and_then(Value::as_bool) {
                track.locked = l;
            }
            let updated_track = track.clone();
            commit_context_manifest(&ctx, next, None, vec![], None, None)?;
            Ok(ToolCallResult::json(json!({ "updated": true, "track": updated_track })))
        }

        "anakot_add_clip" => {
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let track_id = req_str(args, "track_id")?;
            let clip_name = req_str(args, "name")?;
            let start = req_f64(args, "timeline_start")?.max(0.0);
            let duration = req_f64(args, "duration")?.max(0.05);

            let mut next = ctx.manifest.clone();
            let track_kind = next
                .tracks
                .iter()
                .find(|t| t.id == track_id)
                .map(|t| t.kind)
                .ok_or_else(|| format!("Track `{track_id}` not found"))?;
            let id = opt_str(args, "id")
                .map(str::to_string)
                .unwrap_or_else(|| format!("clip-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));
            if next.clips.iter().any(|c| c.id == id) {
                return Err(format!("Clip ID `{id}` already exists"));
            }

            let mut clip = Clip::new(id.clone(), track_id, track_kind, clip_name, start, duration);
            let _ = apply_clip_patch(&mut clip, args)?;
            next.clips.push(clip);

            let saved = commit_context_manifest(
                &ctx,
                next,
                Some(format!("Added clip {clip_name}")),
                vec![id.clone()],
                Some(start),
                Some(clip_name.to_string()),
            )?;
            let committed_clip = saved.clips.iter().find(|c| c.id == id).cloned();
            Ok(ToolCallResult::json(json!({ "added": true, "clip": committed_clip })))
        }

        "anakot_update_clip" => {
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let clip_id = req_str(args, "clip_id")?;
            let mut next = ctx.manifest.clone();
            let new_track_kind = if let Some(tid) = opt_str(args, "track_id") {
                Some(
                    next.tracks
                        .iter()
                        .find(|t| t.id == tid)
                        .map(|t| t.kind)
                        .ok_or_else(|| format!("Track `{tid}` not found"))?,
                )
            } else {
                None
            };
            let (vector_source_changed, clip_name, clip_start) = {
                let clip = next
                    .clips
                    .iter_mut()
                    .find(|c| c.id == clip_id)
                    .ok_or_else(|| format!("Clip `{clip_id}` not found"))?;
                if let Some(n) = opt_str(args, "name") {
                    clip.name = n.to_string();
                }
                if let Some(tid) = opt_str(args, "track_id") {
                    clip.track_id = tid.to_string();
                    if let Some(k) = new_track_kind {
                        clip.kind = k;
                    }
                }
                if let Some(s) = opt_f64(args, "timeline_start") {
                    clip.timeline_start = s.max(0.0);
                }
                if let Some(d) = opt_f64(args, "duration") {
                    clip.duration = d.max(0.05);
                }
                let changed = apply_clip_patch(clip, args)?;
                (changed, clip.name.clone(), clip.timeline_start)
            };
            if vector_source_changed {
                invalidate_clip_vector_for_resync(&mut next, clip_id);
            }
            let saved = commit_context_manifest(
                &ctx,
                next,
                Some(format!("Updated {clip_name}")),
                vec![clip_id.to_string()],
                Some(clip_start),
                Some(clip_name),
            )?;
            let updated_clip = saved.clips.iter().find(|c| c.id == clip_id).cloned();
            Ok(ToolCallResult::json(json!({ "updated": true, "clip": updated_clip })))
        }

        "anakot_edit_timeline" => {
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let op = req_str(args, "op")?;
            let mut next = ctx.manifest.clone();
            let collision = parse_collision_mode(opt_str(args, "collision_mode"));
            let clip_ids: Vec<String> = args
                .get("clip_ids")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_else(|| {
                    opt_str(args, "clip_id")
                        .map(|id| vec![id.to_string()])
                        .unwrap_or_default()
                });

            let detail = match op {
                "move" => {
                    let delta = req_f64(args, "delta_sec")?;
                    let target = opt_str(args, "target_track_id");
                    move_clips(&mut next, &clip_ids, delta, target, collision)
                        .map_err(|e| e.to_string())?;
                    json!({ "op": "move", "clipIds": clip_ids })
                }
                "trim" => {
                    let cid = req_str(args, "clip_id")?;
                    let edge = match req_str(args, "edge")?.to_ascii_lowercase().as_str() {
                        "start" => TrimEdge::Start,
                        "end" => TrimEdge::End,
                        other => return Err(format!("Unknown trim edge `{other}`")),
                    };
                    let new_time = req_f64(args, "new_time_sec")?;
                    trim_clip(&mut next, cid, edge, new_time, collision)
                        .map_err(|e| e.to_string())?;
                    json!({ "op": "trim", "clipId": cid })
                }
                "split" => {
                    let time_sec = req_f64(args, "time_sec")?;
                    let filter = if clip_ids.is_empty() {
                        None
                    } else {
                        Some(clip_ids.as_slice())
                    };
                    let created = split_at_playhead(&mut next, time_sec, filter)
                        .map_err(|e| e.to_string())?;
                    json!({ "op": "split", "newClipIds": created })
                }
                "delete" => {
                    let removed = delete_clips(&mut next, &clip_ids);
                    json!({ "op": "delete", "removedClipIds": removed })
                }
                "ripple_delete" => {
                    let removed = ripple_delete(&mut next, &clip_ids);
                    json!({ "op": "ripple_delete", "removedClipIds": removed })
                }
                "duplicate" => {
                    let created = duplicate_clips(&mut next, &clip_ids, Some(0.25));
                    json!({ "op": "duplicate", "newClipIds": created })
                }
                "ripple_trim" => {
                    let cid = req_str(args, "clip_id")?;
                    let side = match req_str(args, "side")?.to_ascii_lowercase().as_str() {
                        "start" => RippleTrimSide::Start,
                        "end" => RippleTrimSide::End,
                        other => return Err(format!("Unknown ripple_trim side `{other}`")),
                    };
                    let time_sec = req_f64(args, "time_sec")?;
                    ripple_trim_to_playhead(&mut next, cid, time_sec, side)
                        .map_err(|e| e.to_string())?;
                    json!({ "op": "ripple_trim", "clipId": cid })
                }
                other => return Err(format!("Unknown timeline edit op `{other}`")),
            };

            let saved = commit_context_manifest(
                &ctx,
                next,
                Some(format!("Timeline edit: {op}")),
                clip_ids,
                None,
                None,
            )?;
            Ok(ToolCallResult::json(json!({
                "ok": true,
                "result": detail,
                "summary": summarize_manifest(&saved, &ctx.motion_scenes),
            })))
        }

        "anakot_manage_modifiers" => {
            let action = req_str(args, "action")?;
            if action == "catalog" {
                let visual: Vec<Value> = visual_modifier_catalog()
                    .map(|e| json!({ "key": e.key, "label": e.label, "category": format!("{:?}", e.category), "description": e.description }))
                    .collect();
                let audio: Vec<Value> = audio_modifier_catalog()
                    .map(|e| json!({ "key": e.key, "label": e.label, "category": format!("{:?}", e.category), "description": e.description }))
                    .collect();
                return Ok(ToolCallResult::json(json!({ "visual": visual, "audio": audio })));
            }

            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let clip_id = req_str(args, "clip_id")?;
            let mut next = ctx.manifest.clone();

            let res = match action {
                "add_visual" => {
                    let key = req_str(args, "effect_key")?;
                    let effect = VisualModifierEffect::from_catalog_key(key)
                        .ok_or_else(|| format!("Unknown visual modifier key `{key}`"))?;
                    let id = add_visual_modifier(&mut next, clip_id, effect)
                        .map_err(|e| e.to_string())?;
                    json!({ "modId": id })
                }
                "add_audio" => {
                    let key = req_str(args, "effect_key")?;
                    let effect = AudioModifierEffect::from_catalog_key(key)
                        .ok_or_else(|| format!("Unknown audio modifier key `{key}`"))?;
                    let id = add_audio_modifier(&mut next, clip_id, effect)
                        .map_err(|e| e.to_string())?;
                    json!({ "modId": id })
                }
                "remove_visual" => {
                    let mod_id = req_str(args, "mod_id")?;
                    remove_visual_modifier(&mut next, clip_id, mod_id)
                        .map_err(|e| e.to_string())?;
                    json!({ "removed": mod_id })
                }
                "remove_audio" => {
                    let mod_id = req_str(args, "mod_id")?;
                    remove_audio_modifier(&mut next, clip_id, mod_id)
                        .map_err(|e| e.to_string())?;
                    json!({ "removed": mod_id })
                }
                "toggle_visual" => {
                    let mod_id = req_str(args, "mod_id")?;
                    let enabled = toggle_visual_modifier(&mut next, clip_id, mod_id)
                        .map_err(|e| e.to_string())?;
                    json!({ "modId": mod_id, "enabled": enabled })
                }
                "toggle_audio" => {
                    let mod_id = req_str(args, "mod_id")?;
                    let enabled = toggle_audio_modifier(&mut next, clip_id, mod_id)
                        .map_err(|e| e.to_string())?;
                    json!({ "modId": mod_id, "enabled": enabled })
                }
                "set_visual_param" => {
                    let mod_id = req_str(args, "mod_id")?;
                    let param_key = req_str(args, "param_key")?;
                    let val = parse_modifier_param_value(args.get("value"))?;
                    update_visual_modifier_param(&mut next, clip_id, mod_id, param_key, val)
                        .map_err(|e| e.to_string())?;
                    json!({ "modId": mod_id, "paramKey": param_key })
                }
                "set_audio_param" => {
                    let mod_id = req_str(args, "mod_id")?;
                    let param_key = req_str(args, "param_key")?;
                    let val = parse_modifier_param_value(args.get("value"))?;
                    update_audio_modifier_param(&mut next, clip_id, mod_id, param_key, val)
                        .map_err(|e| e.to_string())?;
                    json!({ "modId": mod_id, "paramKey": param_key })
                }
                other => return Err(format!("Unknown modifier action `{other}`")),
            };

            commit_context_manifest(
                &ctx,
                next,
                Some(format!("Updated modifiers on {clip_id}")),
                vec![clip_id.to_string()],
                None,
                None,
            )?;
            Ok(ToolCallResult::json(json!({ "ok": true, "result": res })))
        }

        "anakot_manage_markers" => {
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let action = req_str(args, "action")?;
            if action == "list" {
                let markers = ctx.manifest.markers.clone().unwrap_or_default();
                return Ok(ToolCallResult::json(json!({ "markers": markers })));
            }
            let mut next = ctx.manifest.clone();
            let markers = next.markers.get_or_insert_with(Vec::new);
            let out = match action {
                "add" => {
                    let m = Marker {
                        id: opt_str(args, "id")
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("marker-{}", &uuid::Uuid::new_v4().simple().to_string()[..8])),
                        name: req_str(args, "name")?.to_string(),
                        time: req_f64(args, "time")?.max(0.0),
                        color: opt_str(args, "color").map(str::to_string),
                    };
                    markers.push(m.clone());
                    markers.sort_by(|a, b| a.time.total_cmp(&b.time));
                    json!({ "added": m })
                }
                "update" => {
                    let id = req_str(args, "id")?;
                    let m = markers
                        .iter_mut()
                        .find(|m| m.id == id)
                        .ok_or_else(|| format!("Marker `{id}` not found"))?;
                    if let Some(n) = opt_str(args, "name") {
                        m.name = n.to_string();
                    }
                    if let Some(t) = opt_f64(args, "time") {
                        m.time = t.max(0.0);
                    }
                    if let Some(c) = opt_str(args, "color") {
                        m.color = Some(c.to_string());
                    }
                    let copy = m.clone();
                    markers.sort_by(|a, b| a.time.total_cmp(&b.time));
                    json!({ "updated": copy })
                }
                "remove" => {
                    let id = req_str(args, "id")?;
                    let before = markers.len();
                    markers.retain(|m| m.id != id);
                    if markers.len() == before {
                        return Err(format!("Marker `{id}` not found"));
                    }
                    json!({ "removed": id })
                }
                other => return Err(format!("Unknown marker action `{other}`")),
            };
            commit_context_manifest(&ctx, next, None, vec![], None, None)?;
            Ok(ToolCallResult::json(out))
        }

        "anakot_list_motion_scenes" => {
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let list: Vec<Value> = ctx
                .motion_scenes
                .iter()
                .map(|(path, scene)| {
                    json!({
                        "relativePath": path,
                        "id": scene.id,
                        "name": scene.name,
                        "width": scene.width,
                        "height": scene.height,
                        "fps": scene.fps,
                        "duration": scene.duration,
                        "layerCount": scene.layers.len(),
                    })
                })
                .collect();
            Ok(ToolCallResult::json(json!({ "scenes": list })))
        }

        "anakot_get_motion_scene" => {
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let rel = req_str(args, "relative_path")?;
            let normalized = if rel.starts_with("motion/") {
                rel.to_string()
            } else {
                format!("motion/{rel}")
            };
            let scene = ctx
                .motion_scenes
                .get(&normalized)
                .or_else(|| ctx.motion_scenes.get(rel))
                .ok_or_else(|| format!("Motion scene `{rel}` not found"))?;
            Ok(ToolCallResult::json(json!({
                "relativePath": normalized,
                "scene": scene,
            })))
        }

        "anakot_upsert_motion_scene" => {
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let raw_rel = req_str(args, "relative_path")?;
            let rel_path = if raw_rel.starts_with("motion/") {
                raw_rel.to_string()
            } else {
                format!("motion/{raw_rel}")
            };
            let scene_val = args
                .get("scene")
                .ok_or_else(|| "Missing required `scene` object".to_string())?;
            let scene: MotionScene = serde_json::from_value(scene_val.clone())
                .map_err(|e| format!("Invalid MotionScene JSON: {e}"))?;

            if let Some(client) = &ctx.live_client {
                client.call(LiveBridgeCommand::UpsertMotionScene {
                    relative_path: rel_path.clone(),
                    scene: scene.clone(),
                })?;
            } else if let Some(root) = &ctx.project_root {
                workspace::write_motion_scene(root, &rel_path, &scene)
                    .map_err(|e| format!("Failed to write motion scene: {e}"))?;
            } else {
                return Err("Project has no disk root and live studio is not connected".to_string());
            }

            let mut placed_clip = None;
            if let Some(track_id) = opt_str(args, "place_on_track_id") {
                let mut next = ctx.manifest.clone();
                if !next.tracks.iter().any(|t| t.id == track_id) {
                    return Err(format!("Track `{track_id}` not found"));
                }
                let start = opt_f64(args, "timeline_start").unwrap_or_else(|| {
                    next.clips
                        .iter()
                        .filter(|c| c.track_id == track_id)
                        .map(|c| c.timeline_end())
                        .fold(0.0_f64, f64::max)
                });
                let clip_name = opt_str(args, "clip_name")
                    .or(scene.name.as_deref())
                    .unwrap_or(&rel_path)
                    .to_string();
                let clip_id = opt_str(args, "clip_id").map(str::to_string).or_else(|| {
                    next.clips
                        .iter()
                        .find(|c| c.motion_path() == Some(rel_path.as_str()))
                        .map(|c| c.id.clone())
                }).unwrap_or_else(|| format!("clip-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]));

                if let Some(existing) = next.clips.iter_mut().find(|c| c.id == clip_id) {
                    existing.track_id = track_id.to_string();
                    existing.name = clip_name.clone();
                    existing.timeline_start = start.max(0.0);
                    existing.duration = scene.duration.max(0.05);
                    existing.motion_scene = Some(rel_path.clone());
                    existing.strip_type = Some(StripType::Motion);
                    apply_clip_patch(existing, args)?;
                    placed_clip = Some(existing.clone());
                } else {
                    let mut clip = Clip::new(
                        clip_id.clone(),
                        track_id,
                        TrackKind::Video,
                        clip_name.clone(),
                        start.max(0.0),
                        scene.duration.max(0.05),
                    );
                    clip.motion_scene = Some(rel_path.clone());
                    clip.strip_type = Some(StripType::Motion);
                    apply_clip_patch(&mut clip, args)?;
                    placed_clip = Some(clip.clone());
                    next.clips.push(clip);
                }

                commit_context_manifest(
                    &ctx,
                    next,
                    Some(format!("AI scene landed: {clip_name}")),
                    vec![clip_id],
                    Some(start.max(0.0)),
                    Some(clip_name),
                )?;
            }

            Ok(ToolCallResult::json(json!({
                "saved": true,
                "relativePath": rel_path,
                "duration": scene.duration,
                "layerCount": scene.layers.len(),
                "clip": placed_clip,
            })))
        }

        "anakot_import_media" => {
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let root = ctx.project_root.as_deref().ok_or_else(|| {
                "Media import requires an on-disk project. Save or open a project folder first."
                    .to_string()
            })?;
            let source_path = PathBuf::from(req_str(args, "source_path")?);
            let kind = match opt_str(args, "kind") {
                Some(raw) => parse_track_kind(raw)?,
                None => {
                    let ext = source_path
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if matches!(ext.as_str(), "mp3" | "wav" | "ogg" | "flac" | "m4a" | "aac") {
                        TrackKind::Audio
                    } else {
                        TrackKind::Video
                    }
                }
            };
            let meta = import_media_files(root, &source_path, kind)
                .map_err(|e| format!("Failed to import media: {e}"))?;

            let mut added_clip = None;
            if let Some(track_id) = opt_str(args, "add_to_track_id") {
                let mut next = ctx.manifest.clone();
                if !next.tracks.iter().any(|t| t.id == track_id) {
                    return Err(format!("Track `{track_id}` not found"));
                }
                let start = opt_f64(args, "timeline_start").unwrap_or_else(|| {
                    next.clips
                        .iter()
                        .filter(|c| c.track_id == track_id)
                        .map(|c| c.timeline_end())
                        .fold(0.0_f64, f64::max)
                });
                let id = format!("clip-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
                let mut clip = Clip::new(
                    id.clone(),
                    track_id,
                    kind,
                    meta.file_name.clone(),
                    start.max(0.0),
                    meta.duration.max(0.5),
                );
                clip.source_path = Some(meta.relative_path.clone());
                clip.source_duration = Some(meta.duration);
                clip.waveform_peaks = meta.waveform_peaks.clone();
                added_clip = Some(clip.clone());
                next.clips.push(clip);
                commit_context_manifest(
                    &ctx,
                    next,
                    Some(format!("Imported {}", meta.file_name)),
                    vec![id],
                    Some(start.max(0.0)),
                    Some(meta.file_name.clone()),
                )?;
            }

            Ok(ToolCallResult::json(json!({
                "imported": true,
                "media": meta,
                "clip": added_clip,
            })))
        }

        "anakot_generate_tts" => {
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let root = ctx.project_root.as_deref().ok_or_else(|| {
                "TTS generation requires an on-disk project folder.".to_string()
            })?;
            let text = req_str(args, "text")?;
            let req = TtsSynthesizeRequest {
                project_root: root.to_string_lossy().into_owned(),
                text: text.to_string(),
                model: parse_tts_model(opt_str(args, "model")),
                voice: parse_tts_voice(opt_str(args, "voice")),
                style_prompt: opt_str(args, "style_prompt").map(str::to_string),
            };
            let rt = tokio::runtime::Runtime::new()
                .map_err(|e| format!("Failed to start async runtime for TTS: {e}"))?;
            let resp = rt.block_on(anakot_tts::tts_synthesize(req))?;

            let mut added_clip = None;
            if let Some(track_id) = opt_str(args, "add_to_track_id") {
                let mut next = ctx.manifest.clone();
                if !next.tracks.iter().any(|t| t.id == track_id) {
                    return Err(format!("Track `{track_id}` not found"));
                }
                let start = opt_f64(args, "timeline_start").unwrap_or_else(|| {
                    next.clips
                        .iter()
                        .filter(|c| c.track_id == track_id)
                        .map(|c| c.timeline_end())
                        .fold(0.0_f64, f64::max)
                });
                let name = opt_str(args, "clip_name").unwrap_or("TTS Voiceover").to_string();
                let id = format!("clip-tts-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
                let mut clip = Clip::new(
                    id.clone(),
                    track_id,
                    TrackKind::Audio,
                    name.clone(),
                    start.max(0.0),
                    resp.duration_sec.max(0.2),
                );
                clip.strip_type = Some(StripType::Sound);
                clip.source_path = Some(resp.relative_path.clone());
                clip.source_duration = Some(resp.duration_sec);
                clip.waveform_peaks = Some(resp.waveform_peaks.clone());
                added_clip = Some(clip.clone());
                next.clips.push(clip);
                commit_context_manifest(
                    &ctx,
                    next,
                    Some(format!("Added voiceover: {name}")),
                    vec![id],
                    Some(start.max(0.0)),
                    Some(name),
                )?;
            }

            Ok(ToolCallResult::json(json!({
                "generated": true,
                "tts": resp,
                "clip": added_clip,
            })))
        }

        "anakot_export_video" => {
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;
            let root = ctx
                .project_root
                .as_deref()
                .ok_or_else(|| "Export requires an on-disk project folder.".to_string())?;
            let raw_out = req_str(args, "output_path")?;
            let out_path = if Path::new(raw_out).is_absolute() {
                PathBuf::from(raw_out)
            } else {
                root.join(raw_out)
            };
            let mut manifest = ctx.manifest.clone();
            manifest.root_dir = root.to_string_lossy().into_owned();
            if let Some(w) = args.get("width").and_then(Value::as_u64) {
                manifest.width = w.max(2) as u32;
            }
            if let Some(h) = args.get("height").and_then(Value::as_u64) {
                manifest.height = h.max(2) as u32;
            }
            if let Some(fps) = opt_f64(args, "fps") {
                manifest.fps = fps.max(1.0);
            }
            let crf = args.get("crf").and_then(Value::as_u64).map(|v| v.min(51) as u8);

            let req = ExportRequest {
                project_root: manifest.root_dir.clone(),
                output_path: out_path.to_string_lossy().into_owned(),
                manifest,
                crf,
                overlay_dir: None,
                include_motion_overlays: false,
            };
            let result = export_video_blocking(&req, |_| {})
                .map_err(|e| format!("Export failed: {e}"))?;
            Ok(ToolCallResult::json(json!({
                "exported": true,
                "outputPath": result,
            })))
        }

        "anakot_control_studio" => {
            let client = LiveBridgeClient::connect_from_config_dir(config_dir)
                .ok_or_else(|| "Live Anakot Studio window is not running (or MCP bridge is disabled). Launch Anakot Studio to use live controls.".to_string())?;
            let action = match req_str(args, "action")? {
                "seek" => StudioControlAction::Seek {
                    time_sec: req_f64(args, "time_sec")?.max(0.0),
                },
                "play" => StudioControlAction::SetPlayback { playing: true },
                "pause" => StudioControlAction::SetPlayback { playing: false },
                "select_clips" => {
                    let clip_ids = args
                        .get("clip_ids")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    StudioControlAction::SelectClips { clip_ids }
                }
                "set_follow_ai" => {
                    let enabled = args
                        .get("enabled")
                        .and_then(Value::as_bool)
                        .ok_or_else(|| "Missing required boolean `enabled`".to_string())?;
                    StudioControlAction::SetFollowAi { enabled }
                }
                "undo" => StudioControlAction::Undo,
                "redo" => StudioControlAction::Redo,
                "toast" => StudioControlAction::ShowToast {
                    message: req_str(args, "message")?.to_string(),
                },
                other => return Err(format!("Unknown control action `{other}`")),
            };
            let resp = client.call(LiveBridgeCommand::ControlStudio(action))?;
            Ok(ToolCallResult::json(resp))
        }

        "anakot_get_editing_guide" => {
            let topic = opt_str(args, "topic").unwrap_or("overview");
            let file_key = match topic {
                "overview" | "skill" => "SKILL.md",
                "motion-graphics" => "references/motion-graphics.md",
                "sequencer-and-effects" => "references/sequencer-and-effects.md",
                "footage-editing" => "references/footage-editing.md",
                "keyframes" => "references/keyframes.md",
                "templates-and-export" => "references/templates-and-export.md",
                "voiceover-tts" => "references/voiceover-tts.md",
                "learned-skills" => "references/learned-skills.md",
                "troubleshooting" => "references/troubleshooting.md",
                other => return Err(format!("Unknown guide topic `{other}`")),
            };
            let content = SKILL_FILES
                .iter()
                .find(|(path, _)| *path == file_key)
                .map(|(_, body)| *body)
                .ok_or_else(|| format!("Guide file `{file_key}` not bundled"))?;
            Ok(ToolCallResult::text(content))
        }

        "anakot_list_commands" => {
            let category_filter = match opt_str(args, "category") {
                Some(raw) => Some(parse_command_category(raw)?),
                None => None,
            };
            let commands: Vec<Value> = list_commands()
                .iter()
                .filter(|spec| category_filter.is_none_or(|cat| spec.category == cat))
                .map(|spec| {
                    json!({
                        "id": spec.id,
                        "category": spec.category,
                        "summary": spec.summary,
                    })
                })
                .collect();
            Ok(ToolCallResult::json(json!({
                "count": commands.len(),
                "commands": commands,
            })))
        }

        "anakot_execute_command" => {
            let cmd_id = req_str(args, "id")?;
            let params = match args.get("params") {
                None | Some(Value::Null) => json!({}),
                Some(v) if v.is_object() => v.clone(),
                Some(_) => return Err("Argument `params` must be a JSON object".to_string()),
            };
            let ctx = load_project_context(config_dir, explicit_project_root, active_project_root.as_deref())?;

            if let Some(client) = &ctx.live_client {
                let result = client.call(LiveBridgeCommand::ExecuteCommand {
                    id: cmd_id.to_string(),
                    params,
                })?;
                return Ok(ToolCallResult::json(json!({
                    "ok": true,
                    "mode": "live",
                    "commandId": cmd_id,
                    "result": result,
                })));
            }

            let mut selection = parse_selection_arg(args)?;
            let mut next = ctx.manifest.clone();
            let text_measure = NoopTextMeasure;
            let layout_runner = NoopLayoutRunner;
            let mut services = CommandServices {
                text_measure: &text_measure,
                layout_runner: &layout_runner,
            };
            let outcome = dispatch_command(&mut next, &mut selection, &mut services, cmd_id, params)
                .map_err(|e| e.to_string())?;
            let pulse_ids: Vec<String> = Vec::new();
            let saved = commit_context_manifest(
                &ctx,
                next,
                Some(format!("Executed {cmd_id}")),
                pulse_ids,
                None,
                None,
            )?;
            Ok(ToolCallResult::json(json!({
                "ok": true,
                "mode": "headless",
                "outcome": outcome,
                "selection": selection,
                "sceneNodeCount": saved.scene.len(),
                "summary": summarize_manifest(&saved, &ctx.motion_scenes),
            })))
        }

        other => Err(format!("Unknown tool `{other}`")),
    }
}

fn parse_command_category(raw: &str) -> Result<CommandCategory, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "node" => Ok(CommandCategory::Node),
        "shape" => Ok(CommandCategory::Shape),
        "vector" => Ok(CommandCategory::Vector),
        "paint" => Ok(CommandCategory::Paint),
        "stroke" => Ok(CommandCategory::Stroke),
        "text" => Ok(CommandCategory::Text),
        "effect" => Ok(CommandCategory::Effect),
        "layout" => Ok(CommandCategory::Layout),
        other => Err(format!(
            "Unknown command category `{other}` (use node, shape, vector, paint, stroke, text, effect, or layout)"
        )),
    }
}

fn parse_selection_arg(args: &Value) -> Result<SceneSelection, String> {
    let Some(raw) = args.get("selection") else {
        return Ok(SceneSelection::default());
    };
    if raw.is_null() {
        return Ok(SceneSelection::default());
    }
    let arr = raw
        .as_array()
        .ok_or_else(|| "Argument `selection` must be an array of positive integer node IDs".to_string())?;
    let mut node_ids = Vec::with_capacity(arr.len());
    for item in arr {
        let id = item
            .as_u64()
            .filter(|&v| v > 0)
            .ok_or_else(|| "Selection node IDs must be positive integers".to_string())?;
        node_ids.push(VectorNodeId(id));
    }
    Ok(SceneSelection { node_ids })
}

fn invalidate_clip_vector_for_resync(manifest: &mut ProjectManifest, clip_id: &str) {
    let (old_root, old_cels) = {
        let Some(clip) = manifest.clips.iter_mut().find(|c| c.id == clip_id) else {
            return;
        };
        let cel_ids: Vec<VectorNodeId> = clip
            .vector_cels
            .as_ref()
            .map(|track| track.cels.iter().map(|entry| entry.root_node_id).collect())
            .unwrap_or_default();
        let root = clip.vector.take();
        clip.vector_cels = None;
        (root, cel_ids)
    };
    if let Some(root_id) = old_root {
        let _ = manifest.scene.remove_subtree(root_id);
    }
    for cel_id in old_cels {
        let _ = manifest.scene.remove_subtree(cel_id);
    }
}

fn apply_clip_patch(clip: &mut Clip, args: &Value) -> Result<bool, String> {
    let mut vector_source_changed = false;
    if let Some(st) = opt_str(args, "strip_type") {
        let parsed: StripType = serde_json::from_value(Value::String(st.to_string()))
            .map_err(|e| format!("Invalid strip_type `{st}`: {e}"))?;
        clip.strip_type = Some(parsed);
    }
    if let Some(ms) = opt_str(args, "motion_scene") {
        clip.motion_scene = Some(ms.to_string());
    }
    if let Some(src) = opt_str(args, "source_path") {
        clip.source_path = Some(src.to_string());
    }
    if let Some(v) = opt_f64(args, "source_in") {
        clip.source_in = v.max(0.0);
    }
    if let Some(v) = opt_f64(args, "volume") {
        clip.volume = v.max(0.0);
    }
    if let Some(v) = opt_f64(args, "pan") {
        clip.pan = Some(v.clamp(-1.0, 1.0));
    }
    if let Some(v) = opt_f64(args, "fade_in") {
        clip.fade_in = Some(v.max(0.0));
    }
    if let Some(v) = opt_f64(args, "fade_out") {
        clip.fade_out = Some(v.max(0.0));
    }
    if let Some(v) = args.get("muted").and_then(Value::as_bool) {
        clip.muted = Some(v);
    }
    if let Some(v) = args.get("locked").and_then(Value::as_bool) {
        clip.locked = Some(v);
    }
    if let Some(bm) = opt_str(args, "blend_mode") {
        let parsed: BlendMode = serde_json::from_value(Value::String(bm.to_string()))
            .map_err(|e| format!("Invalid blend_mode `{bm}`: {e}"))?;
        clip.blend_mode = Some(parsed);
    }
    if let Some(t) = args.get("transform").filter(|v| !v.is_null()) {
        clip.transform = serde_json::from_value::<ClipTransform>(t.clone())
            .map_err(|e| format!("Invalid transform: {e}"))?;
    }
    if let Some(t) = args.get("text").filter(|v| !v.is_null()) {
        let mut parsed = serde_json::from_value::<TextStripData>(t.clone())
            .map_err(|e| format!("Invalid text strip data: {e}"))?;
        anakot_core::sanitize_text_strip_data(&mut parsed);
        clip.text = Some(parsed);
        vector_source_changed = true;
        if clip.strip_type.is_none() {
            clip.strip_type = Some(StripType::Text);
        }
    }
    if let Some(s) = args.get("shape").filter(|v| !v.is_null()) {
        let mut parsed = serde_json::from_value::<ShapeStripData>(s.clone())
            .map_err(|e| format!("Invalid shape strip data: {e}"))?;
        parsed.sanitize();
        clip.shape = Some(parsed);
        vector_source_changed = true;
        if clip.strip_type.is_none() {
            clip.strip_type = Some(StripType::Shape);
        }
    }
    if let Some(p) = args.get("paint").filter(|v| !v.is_null()) {
        let mut parsed = serde_json::from_value::<PaintStripData>(p.clone())
            .map_err(|e| format!("Invalid paint strip data: {e}"))?;
        parsed.sanitize();
        clip.paint = Some(parsed);
        vector_source_changed = true;
        if clip.strip_type.is_none() {
            clip.strip_type = Some(StripType::Paint);
        }
    }
    if let Some(b) = args.get("background").filter(|v| !v.is_null()) {
        let mut parsed = serde_json::from_value::<BackgroundStripData>(b.clone())
            .map_err(|e| format!("Invalid background strip data: {e}"))?;
        parsed.sanitize();
        clip.background = Some(parsed);
        if clip.strip_type.is_none() {
            clip.strip_type = Some(StripType::Background);
        }
    }
    if let Some(t) = args.get("intro_transition").filter(|v| !v.is_null()) {
        clip.intro_transition = Some(
            serde_json::from_value::<Transition>(t.clone())
                .map_err(|e| format!("Invalid intro_transition: {e}"))?,
        );
    }
    if let Some(t) = args.get("outro_transition").filter(|v| !v.is_null()) {
        clip.outro_transition = Some(
            serde_json::from_value::<Transition>(t.clone())
                .map_err(|e| format!("Invalid outro_transition: {e}"))?,
        );
    }
    if let Some(kf) = args.get("keyframes").filter(|v| !v.is_null()) {
        clip.keyframes = Some(
            serde_json::from_value(kf.clone())
                .map_err(|e| format!("Invalid keyframes map: {e}"))?,
        );
    }
    if let Some(ckf) = args.get("color_keyframes").filter(|v| !v.is_null()) {
        clip.color_keyframes = Some(
            serde_json::from_value(ckf.clone())
                .map_err(|e| format!("Invalid color_keyframes map: {e}"))?,
        );
    }
    if let Some(skf) = args.get("step_keyframes").filter(|v| !v.is_null()) {
        clip.step_keyframes = Some(
            serde_json::from_value(skf.clone())
                .map_err(|e| format!("Invalid step_keyframes map: {e}"))?,
        );
    }
    Ok(vector_source_changed)
}

fn parse_modifier_param_value(raw: Option<&Value>) -> Result<ModifierParamValue, String> {
    let val = raw.ok_or_else(|| "Missing required `value` argument".to_string())?;
    if let Some(b) = val.as_bool() {
        return Ok(ModifierParamValue::Bool(b));
    }
    if let Some(f) = val.as_f64() {
        return Ok(ModifierParamValue::Float(f as f32));
    }
    if let Some(arr) = val.as_array() {
        if arr.len() == 4 {
            let mut rgba = [0.0_f32; 4];
            for (i, item) in arr.iter().enumerate() {
                rgba[i] = item
                    .as_f64()
                    .ok_or_else(|| "Color array must contain 4 numbers".to_string())?
                    as f32;
            }
            return Ok(ModifierParamValue::Color(rgba));
        }
    }
    Err("Unsupported modifier parameter value (expected number, bool, or [r,g,b,a])".to_string())
}
