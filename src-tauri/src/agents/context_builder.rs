//! Generates `<projectRoot>/.ai-editor/CONTEXT.md` for AI agent runs.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::models::agent::AgentPromptRequest;
use crate::models::project::{
    Clip, PropFieldType, PropValue, ProjectManifest, TemplateMeta, Track, TrackKind,
};

pub const CONTEXT_DIR: &str = ".ai-editor";
pub const CONTEXT_FILE_NAME: &str = "CONTEXT.md";

/// Build the full markdown context document for a prompt request.
pub fn build_context_markdown(request: &AgentPromptRequest) -> String {
    let manifest = &request.manifest;
    let mut out = String::new();

    writeln!(out, "# CutCode Studio Project Context").unwrap();
    writeln!(out).unwrap();
    writeln!(out, "## Timeline Snapshot").unwrap();
    writeln!(out, "- Project: {}", manifest.name).unwrap();
    writeln!(
        out,
        "- Canvas: {}x{} @ {} fps",
        manifest.width, manifest.height, manifest.fps
    )
    .unwrap();
    writeln!(
        out,
        "- Duration: {}s ({} clips across {} tracks)",
        format_number(project_duration(manifest)),
        manifest.clips.len(),
        manifest.tracks.len()
    )
    .unwrap();
    writeln!(out, "- Project Root: {}", manifest.root_dir).unwrap();
    writeln!(out).unwrap();

    write_tracks(&mut out, manifest);

    if request.include_playhead_context {
        writeln!(out, "## Playhead").unwrap();
        let frame = if manifest.fps > 0.0 {
            (request.playhead_time * manifest.fps).round() as i64
        } else {
            0
        };
        writeln!(
            out,
            "- Time: {}s (frame {} at {} fps)",
            format_number(request.playhead_time),
            frame,
            manifest.fps
        )
        .unwrap();
        writeln!(out).unwrap();
    }

    if request.include_selected_clip_context {
        write_selected_clips(&mut out, manifest, &request.selected_clip_ids);
    }

    if request.include_templates_context {
        write_templates(&mut out, &manifest.templates);
    }

    if let Some(reference) = &request.reference_video {
        writeln!(out, "## Reference Video").unwrap();
        writeln!(out, "- File: {}", reference.file_name).unwrap();
        writeln!(out, "- Source Path: {}", reference.source_path).unwrap();
        writeln!(
            out,
            "- Metadata: {}x{} @ {} fps, {}s ({} storyboard frames)",
            reference.width,
            reference.height,
            reference.fps,
            format_number(reference.duration),
            reference.frame_paths.len()
        )
        .unwrap();
        writeln!(out, "- Storyboard Frames:").unwrap();
        if reference.frame_paths.is_empty() {
            writeln!(out, "  - (no storyboard frames)").unwrap();
        } else {
            for frame_path in &reference.frame_paths {
                writeln!(out, "  - `{}`", frame_path).unwrap();
            }
        }
        writeln!(out).unwrap();
    }

    out.push_str("## Editing Skill\n");
    out.push_str(
        "Before editing, read `.ai-editor/skills/cutcode-video-editor/SKILL.md` and the relevant \
reference under `.ai-editor/skills/cutcode-video-editor/references/`:\n\
- `footage-editing.md` — cutting, trimming, splitting, layering, audio, captions, reference matching\n\
- `motion-graphics.md` — Canvas2D motion module recipes and runtime contract\n\
- `keyframes.md` — transform, prop, and volume keyframes\n\
- `templates-and-export.md` — templates and exported-MP4 capabilities\n\
- `troubleshooting.md` — validation checklist and errors\n\n",
    );

    out.push_str("## Instructions\n");
    out.push_str(
        "Use the timeline snapshot above as the source of truth. Project state lives in `project.json`, \
motion modules live under `motion/`, and edits should keep the project runnable in CutCode Studio.\n\n\
Keep `project.json` valid camelCase JSON and preserve existing ids. `motion/*.ts` modules must export \
a named `render(ctx, state)` function, stay self-contained (no imports), and be deterministic (no \
random or clock calls). Times are seconds; keyframe `time` and motion `state.time` are clip-local. \
Make edits directly on disk (atomic write for `project.json`) and report what changed.\n\n\
Export facts: `motion_gfx` overlays and static `volume`/`fadeIn`/`fadeOut` are rendered in the \
exported MP4; A/B transforms/keyframes and `volume` keyframes are preview-only.\n",
    );

    out
}

/// Write `CONTEXT.md` to `<project_root>/.ai-editor/CONTEXT.md`, creating directories as needed.
pub fn write_context_file(
    project_root: &Path,
    request: &AgentPromptRequest,
) -> Result<PathBuf, String> {
    let dir = project_root.join(CONTEXT_DIR);
    std::fs::create_dir_all(&dir)
        .map_err(|err| format!("Failed to create {}: {err}", dir.display()))?;
    let path = dir.join(CONTEXT_FILE_NAME);
    let markdown = build_context_markdown(request);
    std::fs::write(&path, markdown)
        .map_err(|err| format!("Failed to write {}: {err}", path.display()))?;
    Ok(path)
}

fn project_duration(manifest: &ProjectManifest) -> f64 {
    manifest
        .clips
        .iter()
        .map(|clip| clip.timeline_start + clip.duration)
        .fold(0.0_f64, f64::max)
}

fn format_number(value: f64) -> String {
    let mut formatted = format!("{value:.3}");
    while formatted.contains('.') && formatted.ends_with('0') {
        formatted.pop();
    }
    if formatted.ends_with('.') {
        formatted.pop();
    }
    if formatted == "-0" {
        formatted = "0".to_string();
    }
    formatted
}

fn track_kind_label(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::MotionGfx => "motion_gfx",
        TrackKind::BCut => "b_cut",
        TrackKind::ACut => "a_cut",
        TrackKind::Voice => "voice",
        TrackKind::Channel => "channel",
    }
}

fn write_tracks(out: &mut String, manifest: &ProjectManifest) {
    writeln!(out, "### Tracks").unwrap();
    if manifest.tracks.is_empty() {
        writeln!(out, "- (no tracks)").unwrap();
        writeln!(out).unwrap();
        return;
    }

    let mut tracks: Vec<&Track> = manifest.tracks.iter().collect();
    tracks.sort_by_key(|track| track.order);

    for track in tracks {
        let flags = track_flags(track);
        if flags.is_empty() {
            writeln!(
                out,
                "- **{}** (`{}`, kind: {})",
                track.name,
                track.id,
                track_kind_label(track.kind)
            )
            .unwrap();
        } else {
            writeln!(
                out,
                "- **{}** (`{}`, kind: {}, {})",
                track.name,
                track.id,
                track_kind_label(track.kind),
                flags
            )
            .unwrap();
        }

        let mut clips: Vec<&Clip> = manifest
            .clips
            .iter()
            .filter(|clip| clip.track_id == track.id)
            .collect();
        clips.sort_by(|a, b| a.timeline_start.total_cmp(&b.timeline_start));
        if clips.is_empty() {
            writeln!(out, "  - (no clips)").unwrap();
        } else {
            for clip in clips {
                write_clip_summary(out, clip);
            }
        }
    }

    let orphan_clips: Vec<&Clip> = manifest
        .clips
        .iter()
        .filter(|clip| !manifest.tracks.iter().any(|track| track.id == clip.track_id))
        .collect();
    if !orphan_clips.is_empty() {
        writeln!(out, "- **Unassigned Clips**").unwrap();
        for clip in orphan_clips {
            write_clip_summary(out, clip);
        }
    }
    writeln!(out).unwrap();
}

fn track_flags(track: &Track) -> String {
    let mut flags = Vec::new();
    if track.muted {
        flags.push("muted");
    }
    if track.hidden {
        flags.push("hidden");
    }
    if track.locked {
        flags.push("locked");
    }
    flags.join(", ")
}

fn write_clip_summary(out: &mut String, clip: &Clip) {
    let end = clip.timeline_start + clip.duration;
    let mut line = format!(
        "  - Clip `{}` \"{}\" ({}): start {}s, duration {}s, end {}s",
        clip.id,
        clip.name,
        track_kind_label(clip.kind),
        format_number(clip.timeline_start),
        format_number(clip.duration),
        format_number(end),
    );
    if let Some(module) = &clip.motion_module {
        write!(line, ", module: {}", module).unwrap();
    }
    if let Some(source) = &clip.source_path {
        write!(line, ", source: {}", source).unwrap();
    }
    if clip.transform.x != 0.0 || clip.transform.y != 0.0 {
        write!(
            line,
            ", transform: ({}, {})",
            format_number(clip.transform.x),
            format_number(clip.transform.y)
        )
        .unwrap();
    }
    writeln!(out, "{line}").unwrap();
}

fn write_selected_clips(out: &mut String, manifest: &ProjectManifest, selected_ids: &[String]) {
    writeln!(out, "## Selected Clip Details").unwrap();
    if selected_ids.is_empty() {
        writeln!(out, "- (no clips selected)").unwrap();
        writeln!(out).unwrap();
        return;
    }

    let mut found_any = false;
    for id in selected_ids {
        let Some(clip) = manifest.clips.iter().find(|clip| &clip.id == id) else {
            continue;
        };
        found_any = true;
        writeln!(out, "### Clip `{}`: {}", clip.id, clip.name).unwrap();
        writeln!(out, "- Track: {}", clip.track_id).unwrap();
        writeln!(out, "- Kind: {}", track_kind_label(clip.kind)).unwrap();
        writeln!(
            out,
            "- Timing: start {}s, duration {}s, end {}s",
            format_number(clip.timeline_start),
            format_number(clip.duration),
            format_number(clip.timeline_start + clip.duration)
        )
        .unwrap();
        if let Some(source) = &clip.source_path {
            writeln!(out, "- Source: {}", source).unwrap();
            writeln!(
                out,
                "- Source In: {}s, Source Duration: {}s",
                format_number(clip.source_in),
                format_number(clip.source_duration.unwrap_or(clip.duration))
            )
            .unwrap();
        }
        if let Some(module) = &clip.motion_module {
            writeln!(out, "- Motion Module: {}", module).unwrap();
        }
        writeln!(
            out,
            "- Transform: x={}, y={}, scale={}, rotation={}, opacity={}",
            format_number(clip.transform.x),
            format_number(clip.transform.y),
            format_number(clip.transform.scale),
            format_number(clip.transform.rotation),
            format_number(clip.transform.opacity)
        )
        .unwrap();
        writeln!(
            out,
            "- Audio: volume={}, muted={}, fadeIn={}, fadeOut={}",
            format_number(clip.volume),
            clip.muted.unwrap_or(false),
            clip.fade_in.map(format_number).unwrap_or_else(|| "none".to_string()),
            clip.fade_out.map(format_number).unwrap_or_else(|| "none".to_string()),
        )
        .unwrap();
        if let Some(color) = &clip.color {
            writeln!(out, "- Color: {}", color).unwrap();
        }
        if let Some(notes) = &clip.notes {
            writeln!(out, "- Notes: {}", notes).unwrap();
        }
        if let Some(props) = &clip.props {
            if props.is_empty() {
                writeln!(out, "- Props: (none)").unwrap();
            } else {
                writeln!(out, "- Props:").unwrap();
                for (key, value) in props {
                    writeln!(out, "  - `{}` = {}", key, format_prop_value(value)).unwrap();
                }
            }
        }
        if let Some(keyframes) = &clip.keyframes {
            if !keyframes.is_empty() {
                writeln!(out, "- Keyframed Properties:").unwrap();
                for (prop, frames) in keyframes {
                    let summary = frames
                        .iter()
                        .map(|frame| {
                            format!(
                                "{}s→{}",
                                format_number(frame.time),
                                format_number(frame.value)
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    writeln!(out, "  - `{}`: {}", prop, summary).unwrap();
                }
            }
        }
        writeln!(out).unwrap();
    }

    if !found_any {
        writeln!(out, "- (selected clip ids not found in the current manifest)").unwrap();
        writeln!(out).unwrap();
    }
}

fn write_templates(out: &mut String, templates: &[TemplateMeta]) {
    writeln!(out, "## Templates").unwrap();
    if templates.is_empty() {
        writeln!(out, "- (no templates available)").unwrap();
        writeln!(out).unwrap();
        return;
    }
    for template in templates {
        write!(out, "- `{}` — **{}**", template.id, template.name).unwrap();
        if let Some(category) = &template.category {
            write!(out, " [{}]", category).unwrap();
        }
        writeln!(
            out,
            ": {} (default duration {}s)",
            template.description,
            format_number(template.default_duration)
        )
        .unwrap();
        if let Some(module_path) = &template.module_path {
            writeln!(out, "  - Module: {}", module_path).unwrap();
        }
        if let Some(source) = &template.source {
            writeln!(out, "  - Source: {}", source).unwrap();
        }
        if let Some(tags) = &template.tags {
            if !tags.is_empty() {
                writeln!(out, "  - Tags: {}", tags.join(", ")).unwrap();
            }
        }
        if !template.prop_schema.is_empty() {
            writeln!(out, "  - Props:").unwrap();
            for field in &template.prop_schema {
                writeln!(
                    out,
                    "    - `{}` ({}): {} — default {}",
                    field.key,
                    field.label,
                    field_type_label(field.field_type),
                    format_prop_value(&field.default_value)
                )
                .unwrap();
            }
        }
    }
    writeln!(out).unwrap();
}

fn field_type_label(kind: PropFieldType) -> &'static str {
    match kind {
        PropFieldType::Text => "text",
        PropFieldType::Color => "color",
        PropFieldType::Number => "number",
        PropFieldType::Boolean => "boolean",
        PropFieldType::Select => "select",
    }
}

fn format_prop_value(value: &PropValue) -> String {
    match value {
        PropValue::Bool(value) => value.to_string(),
        PropValue::Number(value) => format_number(*value),
        PropValue::String(value) => format!("\"{value}\""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::agent::AiProviderId;
    use crate::models::project::{
        ClipTransform, Keyframe, PropSchemaField, ReferenceVideoInfo, TemplateMeta, Track,
    };
    use std::collections::BTreeMap;

    fn sample_manifest() -> ProjectManifest {
        let mut props = BTreeMap::new();
        props.insert("title".to_string(), PropValue::String("Speaker Name".to_string()));
        props.insert("accentWidth".to_string(), PropValue::Number(8.0));

        let mut keyframes = BTreeMap::new();
        keyframes.insert(
            "opacity".to_string(),
            vec![
                Keyframe {
                    id: "kf-1".to_string(),
                    time: 0.0,
                    value: 0.0,
                    easing: Default::default(),
                },
                Keyframe {
                    id: "kf-2".to_string(),
                    time: 0.5,
                    value: 1.0,
                    easing: Default::default(),
                },
            ],
        );

        ProjectManifest {
            version: "1.0.0".to_string(),
            id: "proj-1".to_string(),
            name: "Demo Video".to_string(),
            root_dir: "/tmp/demo".to_string(),
            width: 1920,
            height: 1080,
            fps: 30.0,
            tracks: vec![
                Track {
                    id: "t-motion".to_string(),
                    kind: TrackKind::MotionGfx,
                    name: "Motion GFX".to_string(),
                    muted: false,
                    hidden: false,
                    locked: false,
                    order: 0,
                    channel: None,
                },
                Track {
                    id: "t-voice".to_string(),
                    kind: TrackKind::Voice,
                    name: "Voice".to_string(),
                    muted: true,
                    hidden: false,
                    locked: false,
                    order: 3,
                    channel: None,
                },
            ],
            clips: vec![
                Clip {
                    id: "clip-1".to_string(),
                    track_id: "t-motion".to_string(),
                    kind: TrackKind::MotionGfx,
                    name: "Lower Third".to_string(),
                    timeline_start: 1.25,
                    duration: 4.0,
                    source_path: None,
                    source_in: 0.0,
                    source_duration: None,
                    motion_module: Some("motion/kinetic-lower-third.ts".to_string()),
                    props: Some(props),
                    transform: ClipTransform::default(),
                    volume: 1.0,
                    muted: Some(false),
                    fade_in: None,
                    fade_out: None,
                    waveform_peaks: None,
                    keyframes: Some(keyframes),
                    color: Some("#38BDF8".to_string()),
                    notes: Some("Keep the title readable".to_string()),
                    strip_type: None,
                    blend_mode: None,
                    locked: None,
                    color_tag: None,
                    effect: None,
                    text: None,
                    modifiers: None,
                    filter: None,
                    flip_x: None,
                    flip_y: None,
                    crop: None,
                    saturation: None,
                    multiply: None,
                },
                Clip {
                    id: "clip-2".to_string(),
                    track_id: "t-voice".to_string(),
                    kind: TrackKind::Voice,
                    name: "Narration".to_string(),
                    timeline_start: 0.0,
                    duration: 6.5,
                    source_path: Some("assets/voice/narration.wav".to_string()),
                    source_in: 0.0,
                    source_duration: Some(6.5),
                    motion_module: None,
                    props: None,
                    transform: ClipTransform::default(),
                    volume: 0.9,
                    muted: None,
                    fade_in: None,
                    fade_out: None,
                    waveform_peaks: None,
                    keyframes: None,
                    color: None,
                    notes: None,
                    strip_type: None,
                    blend_mode: None,
                    locked: None,
                    color_tag: None,
                    effect: None,
                    text: None,
                    modifiers: None,
                    filter: None,
                    flip_x: None,
                    flip_y: None,
                    crop: None,
                    saturation: None,
                    multiply: None,
                },
            ],
            templates: vec![TemplateMeta {
                id: "kinetic-lower-third".to_string(),
                name: "Kinetic Lower Third".to_string(),
                description: "Animated bar and title".to_string(),
                category: Some("Lower Thirds".to_string()),
                default_duration: 4.0,
                module_path: Some("motion/kinetic-lower-third.ts".to_string()),
                source: None,
                prop_schema: vec![PropSchemaField {
                    key: "title".to_string(),
                    label: "Title".to_string(),
                    field_type: PropFieldType::Text,
                    default_value: PropValue::String("Speaker Name".to_string()),
                    min: None,
                    max: None,
                    step: None,
                    options: None,
                    keyframable: Some(false),
                }],
                tags: Some(vec!["lower-third".to_string()]),
            }],
            markers: None,
            created_at: "2026-12-14T00:00:00Z".to_string(),
            updated_at: "2026-12-14T00:00:00Z".to_string(),
        }
    }

    fn sample_request() -> AgentPromptRequest {
        AgentPromptRequest {
            run_id: Some("run-1".to_string()),
            provider_id: AiProviderId::Claude,
            project_root: "/tmp/demo".to_string(),
            prompt: "Add a lower third".to_string(),
            manifest: sample_manifest(),
            playhead_time: 2.5,
            selected_clip_ids: vec!["clip-1".to_string()],
            include_playhead_context: true,
            include_selected_clip_context: true,
            include_templates_context: true,
            reference_video: Some(ReferenceVideoInfo {
                id: "ref-1".to_string(),
                source_path: "/tmp/reference.mp4".to_string(),
                file_name: "reference.mp4".to_string(),
                duration: 6.0,
                width: 1920,
                height: 1080,
                fps: 60.0,
                frame_paths: vec![
                    ".ai-editor/reference_frames/ref_1_01.jpg".to_string(),
                    ".ai-editor/reference_frames/ref_1_02.jpg".to_string(),
                ],
            }),
            custom_binary_path: None,
            pty_session_id: None,
        }
    }

    #[test]
    fn context_markdown_includes_full_timeline_snapshot() {
        let request = sample_request();
        let md = build_context_markdown(&request);

        assert!(md.contains("# CutCode Studio Project Context"));
        assert!(md.contains("Project: Demo Video"));
        assert!(md.contains("Canvas: 1920x1080 @ 30 fps"));
        assert!(md.contains("Duration: 6.5s"));
        assert!(md.contains("Motion GFX"));
        assert!(md.contains("Lower Third"));
        assert!(md.contains("Narration"));
        assert!(md.contains("motion/kinetic-lower-third.ts"));
        assert!(md.contains("Track") || md.contains("Tracks"));
    }

    #[test]
    fn context_markdown_includes_playhead_selected_clip_templates_and_reference_frames() {
        let request = sample_request();
        let md = build_context_markdown(&request);

        assert!(md.contains("## Playhead"));
        assert!(md.contains("2.5s"));
        assert!(md.contains("frame 75"));

        assert!(md.contains("## Selected Clip Details"));
        assert!(md.contains("Clip `clip-1`: Lower Third"));
        assert!(md.contains("Keep the title readable"));
        assert!(md.contains("`title` = \"Speaker Name\""));
        assert!(md.contains("opacity"));
        assert!(md.contains("#38BDF8"));

        assert!(md.contains("## Templates"));
        assert!(md.contains("Kinetic Lower Third"));
        assert!(md.contains("kinetic-lower-third"));
        assert!(md.contains("Animated bar and title"));

        assert!(md.contains("## Reference Video"));
        assert!(md.contains("reference.mp4"));
        assert!(md.contains(".ai-editor/reference_frames/ref_1_01.jpg"));
        assert!(md.contains(".ai-editor/reference_frames/ref_1_02.jpg"));

        assert!(md.contains("## Editing Skill"));
        assert!(md.contains(".ai-editor/skills/cutcode-video-editor/SKILL.md"));
        assert!(md.contains("references/"));
        assert!(md.contains("preview-only"));
    }

    #[test]
    fn context_markdown_respects_include_flags() {
        let mut request = sample_request();
        request.include_playhead_context = false;
        request.include_selected_clip_context = false;
        request.include_templates_context = false;
        let md = build_context_markdown(&request);

        assert!(!md.contains("## Playhead"));
        assert!(!md.contains("## Selected Clip Details"));
        assert!(!md.contains("## Templates"));
        assert!(!md.contains("Keep the title readable"));
        assert!(!md.contains("Kinetic Lower Third"));

        // Timeline snapshot and reference storyboard frames are still present.
        assert!(md.contains("## Timeline Snapshot"));
        assert!(md.contains("Lower Third"));
        assert!(md.contains("## Reference Video"));
        assert!(md.contains(".ai-editor/reference_frames/ref_1_01.jpg"));
    }

    #[test]
    fn context_markdown_without_reference_omits_reference_section() {
        let mut request = sample_request();
        request.reference_video = None;
        let md = build_context_markdown(&request);
        assert!(!md.contains("## Reference Video"));
    }

    #[test]
    fn write_context_file_creates_ai_editor_directory() {
        let temp = tempfile::tempdir().unwrap();
        let mut request = sample_request();
        request.project_root = temp.path().to_string_lossy().into_owned();
        request.manifest.root_dir = request.project_root.clone();

        let path = write_context_file(temp.path(), &request).unwrap();
        assert_eq!(path, temp.path().join(".ai-editor").join("CONTEXT.md"));
        let content = std::fs::read_to_string(&path).unwrap();
        assert!(content.contains("Demo Video"));
        assert!(content.contains("## Playhead"));
    }
}
