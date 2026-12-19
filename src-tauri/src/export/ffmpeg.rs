//! FFmpeg multi-track export argument builder and runner (Task 3).
//!
//! The export filter graph composites:
//! - a black project-resolution base canvas,
//! - A-cut clips then B-cut clips as timed video overlays (with trim/scale/pad),
//! - optional rendered motion-graphics PNG sequence (`frame_%06d.png`) as a
//!   full-frame overlay,
//! - A-cut/B-cut clip audio + Voice track audio trimmed, volume-adjusted,
//!   faded, delayed to their timeline positions, resampled and mixed.

use crate::export::ExportError;
use crate::media::probe::{probe_media, ProbeInfo};
use crate::models::project::{
    Clip, ExportProgress, ExportRequest, ExportStatus, ProjectManifest, TrackKind,
};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// CRF used when the export request does not specify one.
pub const DEFAULT_EXPORT_CRF: u8 = 20;
/// Fallback duration for an empty timeline (seconds).
pub const EMPTY_TIMELINE_DURATION: f64 = 1.0;
/// Overlay PNG sequence filename pattern relative to `overlay_dir`.
pub const OVERLAY_FRAME_PATTERN: &str = "frame_%06d.png";

fn format_sec(value: f64) -> String {
    if value.is_finite() {
        format!("{:.3}", value.max(0.0))
    } else {
        "0.000".to_string()
    }
}

fn format_rate(value: f64) -> String {
    if value.is_finite() && value > 0.0 {
        format!("{value:.3}")
    } else {
        "30.000".to_string()
    }
}

fn format_volume(value: f64) -> String {
    if value.is_finite() {
        format!("{:.3}", value.max(0.0))
    } else {
        "0.000".to_string()
    }
}

/// Inspect `dir` for an existing numbered PNG sequence and return its input
/// pattern (e.g. `frame_%06d.png`) plus the first frame number. Falls back to
/// [`OVERLAY_FRAME_PATTERN`] starting at 0 when the directory is missing or
/// contains no numbered PNGs.
fn detect_overlay_sequence(dir: &str) -> (String, u32) {
    let default = (OVERLAY_FRAME_PATTERN.to_string(), 0_u32);
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return default,
    };

    let mut best: Option<(u32, String)> = None;
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().into_owned();
        let lower = file_name.to_ascii_lowercase();
        if !lower.ends_with(".png") {
            continue;
        }
        let stem = &file_name[..file_name.len() - 4];
        let digit_start = stem
            .char_indices()
            .rev()
            .take_while(|(_, ch)| ch.is_ascii_digit())
            .last()
            .map(|(idx, _)| idx);
        let Some(digit_start) = digit_start else {
            continue;
        };
        let prefix = &stem[..digit_start];
        let digits = &stem[digit_start..];
        let Ok(number) = digits.parse::<u32>() else {
            continue;
        };
        let width = digits.len();
        match &best {
            Some((best_number, _)) if *best_number <= number => {}
            _ => best = Some((number, format!("{prefix}%0{width}d.png"))),
        }
    }

    match best {
        Some((start, pattern)) => (pattern, start),
        None => default,
    }
}

/// Resolve a clip's `sourcePath` against the project root (absolute paths kept
/// as-is).
pub fn resolve_clip_path(project_root: &str, source_path: &str) -> PathBuf {
    let path = Path::new(source_path);
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        Path::new(project_root).join(path)
    }
}

/// Total timeline duration implied by the manifest clips (max of
/// `timelineStart + duration`). Returns `0.0` for an empty manifest.
pub fn timeline_duration(manifest: &ProjectManifest) -> f64 {
    manifest
        .clips
        .iter()
        .filter_map(|clip| {
            if clip.duration.is_finite() && clip.duration > 0.0 {
                let start = if clip.timeline_start.is_finite() {
                    clip.timeline_start.max(0.0)
                } else {
                    0.0
                };
                Some(start + clip.duration)
            } else {
                None
            }
        })
        .fold(0.0_f64, f64::max)
}

/// Timeline duration with a deterministic minimum so zero-clip exports still
/// produce a valid short MP4.
pub fn effective_timeline_duration(manifest: &ProjectManifest) -> f64 {
    let total = timeline_duration(manifest);
    if total.is_finite() && total > 0.0 {
        total
    } else {
        EMPTY_TIMELINE_DURATION
    }
}

fn track_flags(manifest: &ProjectManifest, clip: &Clip) -> (bool, bool) {
    match manifest.tracks.iter().find(|track| track.id == clip.track_id) {
        Some(track) => (track.hidden, track.muted),
        None => (false, false),
    }
}

fn has_source(clip: &Clip) -> bool {
    clip.source_path
        .as_deref()
        .map(|source| !source.trim().is_empty())
        .unwrap_or(false)
}

fn build_audio_chain(input_index: usize, clip: &Clip) -> String {
    let duration = if clip.duration.is_finite() {
        clip.duration.max(0.0)
    } else {
        0.0
    };
    let source_in = if clip.source_in.is_finite() {
        clip.source_in.max(0.0)
    } else {
        0.0
    };
    let start = if clip.timeline_start.is_finite() {
        clip.timeline_start.max(0.0)
    } else {
        0.0
    };

    let mut chain = format!(
        "[{input_index}:a]atrim=start={}:duration={},asetpts=PTS-STARTPTS,volume={}",
        format_sec(source_in),
        format_sec(duration),
        format_volume(clip.volume)
    );

    if let Some(fade_in) = clip.fade_in {
        let fade = if fade_in.is_finite() {
            fade_in.clamp(0.0, duration)
        } else {
            0.0
        };
        if fade > 0.0 {
            chain.push_str(&format!(",afade=t=in:st=0.000:d={}", format_sec(fade)));
        }
    }

    if let Some(fade_out) = clip.fade_out {
        let fade = if fade_out.is_finite() {
            fade_out.clamp(0.0, duration)
        } else {
            0.0
        };
        if fade > 0.0 {
            let fade_start = (duration - fade).max(0.0);
            chain.push_str(&format!(
                ",afade=t=out:st={}:d={}",
                format_sec(fade_start),
                format_sec(fade)
            ));
        }
    }

    let delay_ms = if start.is_finite() {
        (start * 1000.0).round().max(0.0) as u64
    } else {
        0
    };
    chain.push_str(&format!(",adelay={delay_ms}:all=1"));
    chain.push_str(
        ",aresample=48000,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo",
    );
    chain
}

struct VideoEntry<'a> {
    clip: &'a Clip,
    input_index: usize,
    include_video: bool,
    include_audio: bool,
}

struct VoiceEntry<'a> {
    clip: &'a Clip,
    input_index: usize,
}

/// Build the deterministic FFmpeg CLI argument vector (without the `ffmpeg`
/// binary itself) for an [`ExportRequest`].
///
/// Handles zero clips gracefully (short black video with no audio stream),
/// muted tracks/clips, volume/fade adjustments, and an optional overlay PNG
/// sequence when `include_motion_overlays` is set and `overlay_dir` is present.
pub fn build_ffmpeg_export_args(request: &ExportRequest) -> Vec<String> {
    let manifest = &request.manifest;
    let width = manifest.width.max(2);
    let height = manifest.height.max(2);
    let fps = if manifest.fps.is_finite() && manifest.fps > 0.0 {
        manifest.fps
    } else {
        30.0
    };
    let fps_text = format_rate(fps);
    let total = effective_timeline_duration(manifest);
    let project_root = request.project_root.as_str();

    let mut inputs: Vec<String> = Vec::new();
    let mut input_count = 0_usize;
    let mut video_entries: Vec<VideoEntry<'_>> = Vec::new();
    let mut voice_entries: Vec<VoiceEntry<'_>> = Vec::new();

    // Assign inputs in a deterministic, layer-aware order: A-cut first, then
    // B-cut (so B-cut composites on top), sorted by timeline start then id.
    let mut video_clips: Vec<&Clip> = manifest
        .clips
        .iter()
        .filter(|clip| {
            matches!(clip.kind, TrackKind::ACut | TrackKind::BCut)
                && clip.duration.is_finite()
                && clip.duration > 0.0
                && has_source(clip)
        })
        .collect();
    video_clips.sort_by(|a, b| {
        let layer_a = if a.kind == TrackKind::ACut { 0 } else { 1 };
        let layer_b = if b.kind == TrackKind::ACut { 0 } else { 1 };
        layer_a
            .cmp(&layer_b)
            .then_with(|| a.timeline_start.total_cmp(&b.timeline_start))
            .then_with(|| a.id.cmp(&b.id))
    });

    for clip in video_clips {
        let (track_hidden, track_muted) = track_flags(manifest, clip);
        let clip_muted = clip.muted.unwrap_or(false);
        let include_video = !track_hidden;
        let include_audio = !track_muted && !clip_muted;
        if !include_video && !include_audio {
            continue;
        }

        let source = clip.source_path.as_deref().unwrap_or("").trim();
        let path = resolve_clip_path(project_root, source);
        inputs.push("-i".to_string());
        inputs.push(path.to_string_lossy().into_owned());
        let input_index = input_count;
        input_count += 1;

        video_entries.push(VideoEntry {
            clip,
            input_index,
            include_video,
            include_audio,
        });
    }

    let mut voice_clips: Vec<&Clip> = manifest
        .clips
        .iter()
        .filter(|clip| {
            clip.kind == TrackKind::Voice
                && clip.duration.is_finite()
                && clip.duration > 0.0
                && has_source(clip)
        })
        .collect();
    voice_clips.sort_by(|a, b| {
        a.timeline_start
            .total_cmp(&b.timeline_start)
            .then_with(|| a.id.cmp(&b.id))
    });

    for clip in voice_clips {
        let (_track_hidden, track_muted) = track_flags(manifest, clip);
        if track_muted || clip.muted.unwrap_or(false) {
            continue;
        }

        let source = clip.source_path.as_deref().unwrap_or("").trim();
        let path = resolve_clip_path(project_root, source);
        inputs.push("-i".to_string());
        inputs.push(path.to_string_lossy().into_owned());
        voice_entries.push(VoiceEntry {
            clip,
            input_index: input_count,
        });
        input_count += 1;
    }

    let overlay_dir = request
        .overlay_dir
        .as_deref()
        .map(str::trim)
        .filter(|dir| !dir.is_empty());
    let has_overlay = request.include_motion_overlays && overlay_dir.is_some();
    let overlay_input_index = if has_overlay {
        let dir = overlay_dir.unwrap_or("").trim_end_matches(['/', '\\']);
        let (pattern, start_number) = detect_overlay_sequence(dir);
        inputs.push("-framerate".to_string());
        inputs.push(fps_text.clone());
        inputs.push("-start_number".to_string());
        inputs.push(start_number.to_string());
        inputs.push("-i".to_string());
        inputs.push(format!("{dir}/{pattern}"));
        Some(input_count)
    } else {
        None
    };

    let mut graph: Vec<String> = Vec::new();
    graph.push(format!(
        "color=c=black:s={width}x{height}:r={fps_text}:d={},format=yuv420p[v0]",
        format_sec(total)
    ));
    let mut current_label = "v0".to_string();
    let mut step = 0_usize;

    for entry in &video_entries {
        if !entry.include_video {
            continue;
        }
        let clip = entry.clip;
        let start = if clip.timeline_start.is_finite() {
            clip.timeline_start.max(0.0)
        } else {
            0.0
        };
        let duration = clip.duration.max(0.0);
        let end = start + duration;
        let source_in = if clip.source_in.is_finite() {
            clip.source_in.max(0.0)
        } else {
            0.0
        };

        let clip_label = format!("vclip{step}");
        graph.push(format!(
            "[{idx}:v]trim=start={src_in}:duration={dur},setpts=PTS-STARTPTS+{start}/TB,scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:color=black,setsar=1,fps={fps_text},format=yuv420p[{clip_label}]",
            idx = entry.input_index,
            src_in = format_sec(source_in),
            dur = format_sec(duration),
            start = format_sec(start),
        ));

        let next_label = format!("v{}", step + 1);
        graph.push(format!(
            "[{current_label}][{clip_label}]overlay=0:0:eof_action=pass:shortest=0:enable='between(t,{start},{end})'[{next_label}]",
            start = format_sec(start),
            end = format_sec(end),
        ));
        current_label = next_label;
        step += 1;
    }

    if let Some(overlay_idx) = overlay_input_index {
        graph.push(format!(
            "[{overlay_idx}:v]setpts=PTS-STARTPTS,format=rgba[ov]"
        ));
        let next_label = format!("v{}", step + 1);
        graph.push(format!(
            "[{current_label}][ov]overlay=0:0:eof_action=pass:shortest=0[{next_label}]"
        ));
        current_label = next_label;
    }

    graph.push(format!("[{current_label}]format=yuv420p[vout]"));

    let mut audio_labels: Vec<String> = Vec::new();
    let mut audio_index = 0_usize;

    for entry in &video_entries {
        if !entry.include_audio {
            continue;
        }
        let label = format!("aud{audio_index}");
        graph.push(format!(
            "{}[{label}]",
            build_audio_chain(entry.input_index, entry.clip)
        ));
        audio_labels.push(label);
        audio_index += 1;
    }

    for entry in &voice_entries {
        let label = format!("aud{audio_index}");
        graph.push(format!(
            "{}[{label}]",
            build_audio_chain(entry.input_index, entry.clip)
        ));
        audio_labels.push(label);
        audio_index += 1;
    }

    let has_audio_output = !audio_labels.is_empty();
    if audio_labels.len() == 1 {
        graph.push(format!("[{}]anull[aout]", audio_labels[0]));
    } else if audio_labels.len() > 1 {
        let mix_inputs: String = audio_labels
            .iter()
            .map(|label| format!("[{label}]"))
            .collect::<Vec<_>>()
            .join("");
        graph.push(format!(
            "{mix_inputs}amix=inputs={}:duration=longest:dropout_transition=0:normalize=0[aout]",
            audio_labels.len()
        ));
    }

    let mut args: Vec<String> = Vec::new();
    args.extend(
        [
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostats",
            "-progress",
            "pipe:1",
            "-y",
        ]
        .into_iter()
        .map(str::to_string),
    );
    args.extend(inputs);
    args.push("-filter_complex".to_string());
    args.push(graph.join(";"));
    args.push("-map".to_string());
    args.push("[vout]".to_string());
    if has_audio_output {
        args.push("-map".to_string());
        args.push("[aout]".to_string());
    }

    args.push("-c:v".to_string());
    args.push("libx264".to_string());
    args.push("-preset".to_string());
    args.push("veryfast".to_string());
    args.push("-crf".to_string());
    args.push(request.crf.unwrap_or(DEFAULT_EXPORT_CRF).to_string());
    args.push("-pix_fmt".to_string());
    args.push("yuv420p".to_string());
    args.push("-r".to_string());
    args.push(fps_text);
    if has_audio_output {
        args.push("-c:a".to_string());
        args.push("aac".to_string());
        args.push("-b:a".to_string());
        args.push("192k".to_string());
        args.push("-ar".to_string());
        args.push("48000".to_string());
    }
    args.push("-t".to_string());
    args.push(format_sec(total));
    args.push("-movflags".to_string());
    args.push("+faststart".to_string());
    args.push(request.output_path.clone());
    args
}

fn emit_progress<F: FnMut(ExportProgress)>(on_progress: &mut F, progress: ExportProgress) {
    on_progress(progress);
}

fn parse_hms_time(value: &str) -> Option<f64> {
    let mut parts = value.split(':');
    let hours: f64 = parts.next()?.trim().parse().ok()?;
    let minutes: f64 = parts.next()?.trim().parse().ok()?;
    let seconds: f64 = parts.next()?.trim().parse().ok()?;
    let total = hours * 3600.0 + minutes * 60.0 + seconds;
    total.is_finite().then_some(total.max(0.0))
}

/// Parse one `-progress pipe:1` output line. `out_time_us`/`out_time_ms` are
/// both emitted in microseconds by FFmpeg; `out_time` is `HH:MM:SS.micro`.
pub fn parse_progress_line(line: &str, last_time_us: &mut Option<i64>) -> Option<f64> {
    let (key, value) = line.split_once('=')?;
    match key.trim() {
        "out_time_us" | "out_time_ms" => {
            let micros = value.trim().parse::<i64>().ok()?;
            if micros < 0 {
                return None;
            }
            *last_time_us = Some(micros);
            Some(micros as f64 / 1_000_000.0)
        }
        "out_time" => parse_hms_time(value.trim()),
        _ => None,
    }
}

fn probe_audio_for_clip(project_root: &str, clip: &Clip) -> Option<ProbeInfo> {
    let source = clip.source_path.as_deref()?.trim();
    if source.is_empty() {
        return None;
    }
    let path = resolve_clip_path(project_root, source);
    probe_media(path).ok()
}

/// Prevent FFmpeg filter failures when a video clip has no audio stream by
/// marking audio-less A/B clips as muted before building the filter graph.
fn prepare_request(request: &ExportRequest) -> ExportRequest {
    let mut prepared = request.clone();
    for index in 0..prepared.manifest.clips.len() {
        let clip = &prepared.manifest.clips[index];
        if !matches!(clip.kind, TrackKind::ACut | TrackKind::BCut) {
            continue;
        }
        if clip.muted == Some(true) {
            continue;
        }
        let (_, track_muted) = track_flags(&prepared.manifest, clip);
        if track_muted {
            continue;
        }
        let needs_mute = matches!(
            probe_audio_for_clip(&request.project_root, clip),
            Some(info) if !info.has_audio
        );
        if needs_mute {
            prepared.manifest.clips[index].muted = Some(true);
        }
    }
    prepared
}

fn run_export_inner<F: FnMut(ExportProgress)>(
    request: &ExportRequest,
    total: f64,
    on_progress: &mut F,
) -> Result<String, ExportError> {
    if request.output_path.trim().is_empty() {
        return Err(ExportError::InvalidRequest(
            "output path cannot be empty".to_string(),
        ));
    }

    if let Some(parent) = Path::new(&request.output_path).parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let prepared = prepare_request(request);
    let args = build_ffmpeg_export_args(&prepared);
    let binary = which::which("ffmpeg").map_err(|_| ExportError::ToolMissing("ffmpeg"))?;

    let mut child = Command::new(binary)
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(ExportError::Io)?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| ExportError::Ffmpeg("failed to capture ffmpeg stdout".to_string()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| ExportError::Ffmpeg("failed to capture ffmpeg stderr".to_string()))?;

    let stderr_handle = std::thread::spawn(move || {
        let mut reader = BufReader::new(stderr);
        let mut buffer = String::new();
        let _ = reader.read_to_string(&mut buffer);
        buffer
    });

    let reader = BufReader::new(stdout);
    let mut last_time_us: Option<i64> = None;
    let mut current_time = 0.0_f64;

    for line in reader.lines() {
        let line = match line {
            Ok(line) => line,
            Err(_) => break,
        };
        if let Some(time) = parse_progress_line(&line, &mut last_time_us) {
            current_time = time;
        }
        if line.trim_start().starts_with("progress=") {
            let clamped_time = current_time.clamp(0.0, total.max(0.0));
            let percent = if total > 0.0 {
                (clamped_time / total * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            emit_progress(
                on_progress,
                ExportProgress {
                    percent,
                    current_time_sec: clamped_time,
                    total_duration_sec: total,
                    status: ExportStatus::Encoding,
                    message: Some(format!("Encoding {:.0}%", percent)),
                    output_path: None,
                },
            );
        }
    }

    let status = child.wait().map_err(ExportError::Io)?;
    let stderr_text = stderr_handle.join().unwrap_or_default();

    if !status.success() {
        let detail = if stderr_text.trim().is_empty() {
            format!("ffmpeg exited with status {status}")
        } else {
            stderr_text.trim().to_string()
        };
        return Err(ExportError::Ffmpeg(detail));
    }

    if !Path::new(&request.output_path).is_file() {
        return Err(ExportError::Ffmpeg(format!(
            "ffmpeg reported success but did not create {}",
            request.output_path
        )));
    }

    Ok(request.output_path.clone())
}

/// Blocking export entry point used by the `export_video` command and tests.
/// Emits `Preparing`, `Encoding`, and terminal `Completed`/`Failed` progress
/// payloads through `on_progress`.
pub fn export_video_blocking<F>(
    request: &ExportRequest,
    mut on_progress: F,
) -> Result<String, ExportError>
where
    F: FnMut(ExportProgress),
{
    let total = effective_timeline_duration(&request.manifest);
    emit_progress(
        &mut on_progress,
        ExportProgress {
            percent: 0.0,
            current_time_sec: 0.0,
            total_duration_sec: total,
            status: ExportStatus::Preparing,
            message: Some("Preparing export".to_string()),
            output_path: None,
        },
    );

    match run_export_inner(request, total, &mut on_progress) {
        Ok(output) => {
            emit_progress(
                &mut on_progress,
                ExportProgress {
                    percent: 100.0,
                    current_time_sec: total,
                    total_duration_sec: total,
                    status: ExportStatus::Completed,
                    message: Some("Export complete".to_string()),
                    output_path: Some(output.clone()),
                },
            );
            Ok(output)
        }
        Err(err) => {
            emit_progress(
                &mut on_progress,
                ExportProgress {
                    percent: 0.0,
                    current_time_sec: 0.0,
                    total_duration_sec: total,
                    status: ExportStatus::Failed,
                    message: Some(err.to_string()),
                    output_path: None,
                },
            );
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::project::{ClipTransform, ProjectManifest, Track};
    use std::path::Path;
    use std::process::Command;

    fn make_manifest(clips: Vec<Clip>) -> ProjectManifest {
        ProjectManifest {
            version: "1.0.0".to_string(),
            id: "proj-test".to_string(),
            name: "Test".to_string(),
            root_dir: "/tmp/project".to_string(),
            width: 1920,
            height: 1080,
            fps: 30.0,
            tracks: vec![
                Track {
                    id: "track-motion".to_string(),
                    kind: TrackKind::MotionGfx,
                    name: "Motion GFX".to_string(),
                    muted: false,
                    hidden: false,
                    locked: false,
                    order: 0,
                    channel: None,
                },
                Track {
                    id: "track-bcut".to_string(),
                    kind: TrackKind::BCut,
                    name: "B-Cut".to_string(),
                    muted: false,
                    hidden: false,
                    locked: false,
                    order: 1,
                    channel: None,
                },
                Track {
                    id: "track-acut".to_string(),
                    kind: TrackKind::ACut,
                    name: "A-Cut".to_string(),
                    muted: false,
                    hidden: false,
                    locked: false,
                    order: 2,
                    channel: None,
                },
                Track {
                    id: "track-voice".to_string(),
                    kind: TrackKind::Voice,
                    name: "Voice".to_string(),
                    muted: false,
                    hidden: false,
                    locked: false,
                    order: 3,
                    channel: None,
                },
            ],
            clips,
            templates: Vec::new(),
            markers: None,
            created_at: "2026-12-17T00:00:00Z".to_string(),
            updated_at: "2026-12-17T00:00:00Z".to_string(),
        }
    }

    fn make_clip(
        id: &str,
        track_id: &str,
        kind: TrackKind,
        source_path: &str,
        timeline_start: f64,
        duration: f64,
    ) -> Clip {
        Clip {
            id: id.to_string(),
            track_id: track_id.to_string(),
            kind,
            name: id.to_string(),
            timeline_start,
            duration,
            source_path: Some(source_path.to_string()),
            source_in: 0.0,
            source_duration: None,
            motion_module: None,
            props: None,
            transform: ClipTransform::default(),
            volume: 1.0,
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
        }
    }

    fn filter_complex_arg(args: &[String]) -> String {
        let idx = args
            .iter()
            .position(|arg| arg == "-filter_complex")
            .expect("filter_complex present");
        args[idx + 1].clone()
    }

    #[test]
    fn builds_a_b_voice_mix_and_overlay_overlay_args() {
        let mut a_clip = make_clip(
            "a1",
            "track-acut",
            TrackKind::ACut,
            "/tmp/a.mp4",
            0.0,
            5.0,
        );
        a_clip.source_in = 1.0;
        a_clip.volume = 0.8;
        a_clip.fade_in = Some(0.5);
        a_clip.fade_out = Some(1.0);
        a_clip.muted = Some(false);

        let mut b_clip = make_clip(
            "b1",
            "track-bcut",
            TrackKind::BCut,
            "/tmp/b.mp4",
            2.0,
            3.0,
        );
        b_clip.volume = 0.5;
        b_clip.fade_in = Some(0.2);
        b_clip.muted = Some(false);

        let mut voice = make_clip(
            "v1",
            "track-voice",
            TrackKind::Voice,
            "/tmp/voice.wav",
            0.5,
            4.0,
        );
        voice.fade_in = Some(0.1);
        voice.fade_out = Some(0.25);
        voice.muted = Some(false);

        let mut muted_voice = make_clip(
            "v2",
            "track-voice",
            TrackKind::Voice,
            "/tmp/muted.wav",
            0.0,
            1.0,
        );
        muted_voice.muted = Some(true);

        let request = ExportRequest {
            project_root: "/tmp/project".to_string(),
            manifest: make_manifest(vec![b_clip, voice, a_clip, muted_voice]),
            output_path: "/tmp/out/final.mp4".to_string(),
            overlay_dir: Some("/tmp/overlays/".to_string()),
            include_motion_overlays: true,
            crf: Some(18),
        };

        let args = build_ffmpeg_export_args(&request);
        let filter = filter_complex_arg(&args);

        // Inputs: A-cut (0), B-cut (1), voice (2), overlay sequence (3).
        let input_positions: Vec<usize> = args
            .iter()
            .enumerate()
            .filter_map(|(i, arg)| (arg == "-i").then_some(i))
            .collect();
        assert_eq!(input_positions.len(), 4);
        assert_eq!(args[input_positions[0] + 1], "/tmp/a.mp4");
        assert_eq!(args[input_positions[1] + 1], "/tmp/b.mp4");
        assert_eq!(args[input_positions[2] + 1], "/tmp/voice.wav");
        assert_eq!(args[input_positions[3] + 1], "/tmp/overlays/frame_%06d.png");
        assert!(args.contains(&"-framerate".to_string()));
        assert!(args.windows(2).any(|w| w[0] == "-framerate" && w[1] == "30.000"));
        assert!(args.windows(2).any(|w| w[0] == "-start_number" && w[1] == "0"));
        assert!(!args.iter().any(|arg| arg.contains("muted.wav")));

        // Base canvas sized to the manifest and timeline duration.
        assert!(filter.contains("color=c=black:s=1920x1080:r=30.000:d=5.000"));
        // A-cut trimmed source_in 1.0 and composited first.
        assert!(filter.contains(
            "[0:v]trim=start=1.000:duration=5.000,setpts=PTS-STARTPTS+0.000/TB"
        ));
        assert!(filter.contains("scale=1920:1080:force_original_aspect_ratio=decrease"));
        assert!(filter.contains("enable='between(t,0.000,5.000)'"));
        // B-cut composited on top of the A-cut result.
        assert!(filter.contains(
            "[1:v]trim=start=0.000:duration=3.000,setpts=PTS-STARTPTS+2.000/TB"
        ));
        assert!(filter.contains("enable='between(t,2.000,5.000)'"));
        // Overlay PNG sequence frame and pass-through EOF behavior.
        assert!(filter.contains("[3:v]setpts=PTS-STARTPTS,format=rgba[ov]"));
        assert!(filter.contains("overlay=0:0:eof_action=pass:shortest=0"));

        // Audio chains: volume + fades + delay + resample + amix.
        assert!(filter.contains(
            "[0:a]atrim=start=1.000:duration=5.000,asetpts=PTS-STARTPTS,volume=0.800,afade=t=in:st=0.000:d=0.500,afade=t=out:st=4.000:d=1.000,adelay=0:all=1"
        ));
        assert!(filter.contains(
            "[1:a]atrim=start=0.000:duration=3.000,asetpts=PTS-STARTPTS,volume=0.500,afade=t=in:st=0.000:d=0.200,adelay=2000:all=1"
        ));
        assert!(filter.contains(
            "[2:a]atrim=start=0.000:duration=4.000,asetpts=PTS-STARTPTS,volume=1.000,afade=t=in:st=0.000:d=0.100,afade=t=out:st=3.750:d=0.250,adelay=500:all=1"
        ));
        assert!(filter.contains("amix=inputs=3:duration=longest:dropout_transition=0:normalize=0[aout]"));

        // Output arguments.
        assert!(args.windows(2).any(|w| w[0] == "-map" && w[1] == "[vout]"));
        assert!(args.windows(2).any(|w| w[0] == "-map" && w[1] == "[aout]"));
        assert!(args.windows(2).any(|w| w[0] == "-c:v" && w[1] == "libx264"));
        assert!(args.windows(2).any(|w| w[0] == "-crf" && w[1] == "18"));
        assert!(args.windows(2).any(|w| w[0] == "-c:a" && w[1] == "aac"));
        assert!(args.windows(2).any(|w| w[0] == "-t" && w[1] == "5.000"));
        assert_eq!(args.last().map(String::as_str), Some("/tmp/out/final.mp4"));
    }

    #[test]
    fn omits_overlay_audio_and_muted_clips_when_appropriate() {
        let mut muted_a = make_clip(
            "a1",
            "track-acut",
            TrackKind::ACut,
            "assets/a-cut/clip.mp4",
            0.0,
            2.0,
        );
        muted_a.muted = Some(true);

        let mut muted_voice = make_clip(
            "v1",
            "track-voice",
            TrackKind::Voice,
            "/tmp/ignored.wav",
            0.0,
            2.0,
        );
        muted_voice.muted = Some(true);

        let request = ExportRequest {
            project_root: "/tmp/project".to_string(),
            manifest: make_manifest(vec![muted_a, muted_voice]),
            output_path: "/tmp/out.mp4".to_string(),
            overlay_dir: Some("/tmp/overlays".to_string()),
            include_motion_overlays: false,
            crf: None,
        };

        let args = build_ffmpeg_export_args(&request);
        let filter = filter_complex_arg(&args);

        // Relative clip paths resolve against project_root.
        assert!(args
            .iter()
            .any(|arg| arg == "/tmp/project/assets/a-cut/clip.mp4"));
        assert!(!args.iter().any(|arg| arg.contains("ignored.wav")));
        assert!(!args.iter().any(|arg| arg.contains("frame_%06d.png")));
        assert!(!filter.contains("[ov]"));
        assert!(!filter.contains("amix"));
        assert!(!filter.contains("volume="));
        assert!(!args.iter().any(|arg| arg == "[aout]"));
        assert!(!args.iter().any(|arg| arg == "aac"));
        assert!(args.windows(2).any(|w| w[0] == "-map" && w[1] == "[vout]"));
        assert!(args.windows(2).any(|w| w[0] == "-crf" && w[1] == "20"));
        assert_eq!(args.last().map(String::as_str), Some("/tmp/out.mp4"));
    }

    #[test]
    fn zero_clips_produce_graceful_deterministic_args() {
        let request = ExportRequest {
            project_root: "/tmp/project".to_string(),
            manifest: make_manifest(Vec::new()),
            output_path: "/tmp/empty.mp4".to_string(),
            overlay_dir: None,
            include_motion_overlays: false,
            crf: None,
        };

        let first = build_ffmpeg_export_args(&request);
        let second = build_ffmpeg_export_args(&request);
        assert_eq!(first, second);

        let filter = filter_complex_arg(&first);
        assert!(filter.contains("color=c=black:s=1920x1080:r=30.000:d=1.000,format=yuv420p[v0]"));
        assert!(filter.contains("[v0]format=yuv420p[vout]"));
        assert!(first.windows(2).any(|w| w[0] == "-map" && w[1] == "[vout]"));
        assert!(!first.iter().any(|arg| arg == "[aout]"));
        assert!(first.windows(2).any(|w| w[0] == "-t" && w[1] == "1.000"));
        assert_eq!(first.last().map(String::as_str), Some("/tmp/empty.mp4"));
    }

    #[test]
    fn parses_progress_lines() {
        let mut last = None;
        assert_eq!(parse_progress_line("out_time_us=1500000", &mut last), Some(1.5));
        assert_eq!(last, Some(1_500_000));
        assert_eq!(parse_progress_line("out_time_ms=2500000", &mut last), Some(2.5));
        assert_eq!(parse_progress_line("out_time=00:00:03.250000", &mut last), Some(3.25));
        assert_eq!(parse_progress_line("progress=continue", &mut last), None);
        assert_eq!(parse_progress_line("out_time_us=N/A", &mut last), None);
    }

    fn tools_available() -> bool {
        which::which("ffmpeg").is_ok() && which::which("ffprobe").is_ok()
    }

    #[test]
    fn synthetic_clip_end_to_end_probe_waveform_storyboard_and_export() {
        if !tools_available() {
            eprintln!("skipping integration test: ffmpeg/ffprobe not on PATH");
            return;
        }

        let dir = tempfile::tempdir().expect("tempdir");
        let project_root = dir.path().join("project");
        fs::create_dir_all(project_root.join("assets/a-cut")).unwrap();
        fs::create_dir_all(project_root.join("assets/voice")).unwrap();

        let source_path = dir.path().join("source.mp4");
        let generate = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=320x180:rate=30:duration=1",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=1",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-shortest",
            ])
            .arg(&source_path)
            .status()
            .expect("spawn ffmpeg synthetic clip");
        assert!(generate.success(), "synthetic clip generation failed");
        assert!(source_path.is_file());

        // 1. Import (copy + probe + waveform).
        let metadata = crate::media::import_media_files(
            &project_root,
            &source_path,
            TrackKind::ACut,
        )
        .expect("import media");
        assert_eq!(metadata.relative_path, "assets/a-cut/source.mp4");
        assert_eq!(metadata.file_name, "source.mp4");
        assert_eq!(metadata.kind, TrackKind::ACut);
        assert!(metadata.has_video);
        assert!(metadata.has_audio);
        assert_eq!(metadata.width, Some(320));
        assert_eq!(metadata.height, Some(180));
        assert!(
            (metadata.duration - 1.0).abs() < 0.25,
            "duration={}",
            metadata.duration
        );
        assert!(metadata.fps.unwrap_or(0.0) > 29.0);
        let peaks = metadata.waveform_peaks.as_ref().expect("waveform peaks");
        assert_eq!(peaks.len(), 200);
        assert!(peaks.iter().all(|p| (0.0..=1.0).contains(p)));
        assert!(peaks.iter().any(|p| *p > 0.05), "expected audible peaks");

        // Confirm re-importing the same file does not clobber the first copy.
        let second = crate::media::import_media_files(
            &project_root,
            &source_path,
            TrackKind::ACut,
        )
        .expect("second import");
        assert_eq!(second.relative_path, "assets/a-cut/source_1.mp4");
        assert_eq!(metadata.relative_path, "assets/a-cut/source.mp4");

        // 2. Direct waveform helper check.
        let direct_peaks = crate::media::waveform::extract_waveform_peaks_default(
            project_root.join(&metadata.relative_path),
        )
        .expect("direct waveform extraction");
        assert_eq!(direct_peaks.len(), 200);

        // 3. Reference storyboard extraction (8 frames).
        let reference = crate::media::reference::extract_reference_storyboard(
            &project_root,
            &source_path,
        )
        .expect("extract reference storyboard");
        assert_eq!(reference.frame_paths.len(), 8);
        assert_eq!(reference.width, 320);
        assert_eq!(reference.height, 180);
        assert!(reference.duration > 0.75);
        for relative in &reference.frame_paths {
            assert!(relative.starts_with(".ai-editor/reference_frames/"));
            let frame_path = project_root.join(relative);
            let size = fs::metadata(&frame_path)
                .unwrap_or_else(|e| panic!("missing frame {}: {e}", frame_path.display()))
                .len();
            assert!(size > 0, "empty storyboard frame {}", frame_path.display());
        }

        // 4. Full multi-track export with A-cut video + Voice audio + overlay.
        let overlay_dir = dir.path().join("overlays");
        fs::create_dir_all(&overlay_dir).unwrap();
        let overlay_status = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=red@0.5:size=320x180:rate=30:duration=5",
                "-frames:v",
                "1",
            ])
            .arg(overlay_dir.join("frame_%06d.png"))
            .status()
            .expect("spawn overlay generation");
        assert!(overlay_status.success());
        let has_overlay_png = fs::read_dir(&overlay_dir)
            .unwrap()
            .flatten()
            .any(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .ends_with(".png")
            });
        assert!(has_overlay_png);

        let clip_duration = metadata.duration.max(0.5);
        let a_clip = make_clip(
            "a1",
            "track-acut",
            TrackKind::ACut,
            &metadata.relative_path,
            0.0,
            clip_duration,
        );
        let mut b_clip = make_clip(
            "b1",
            "track-bcut",
            TrackKind::BCut,
            &metadata.relative_path,
            0.4,
            0.5,
        );
        b_clip.volume = 0.5;
        b_clip.muted = Some(false);

        let mut voice_clip = make_clip(
            "v1",
            "track-voice",
            TrackKind::Voice,
            &metadata.relative_path,
            0.0,
            clip_duration,
        );
        voice_clip.volume = 0.7;
        voice_clip.fade_in = Some(0.1);
        voice_clip.fade_out = Some(0.1);

        let mut manifest = make_manifest(vec![a_clip, voice_clip, b_clip]);
        manifest.width = 320;
        manifest.height = 180;
        manifest.fps = 30.0;
        manifest.root_dir = project_root.to_string_lossy().into_owned();

        let output_path = dir.path().join("out").join("final.mp4");
        let request = ExportRequest {
            project_root: project_root.to_string_lossy().into_owned(),
            manifest,
            output_path: output_path.to_string_lossy().into_owned(),
            overlay_dir: Some(overlay_dir.to_string_lossy().into_owned()),
            include_motion_overlays: true,
            crf: Some(28),
        };

        let mut statuses = Vec::new();
        let exported = export_video_blocking(&request, |progress| {
            statuses.push(progress.status);
        })
        .expect("export video");
        assert_eq!(exported, request.output_path);
        assert!(output_path.is_file());
        assert!(fs::metadata(&output_path).unwrap().len() > 1_000);
        assert_eq!(statuses.first(), Some(&ExportStatus::Preparing));
        assert_eq!(statuses.last(), Some(&ExportStatus::Completed));

        let exported_info =
            probe_media(&output_path).expect("probe exported mp4");
        assert!(exported_info.has_video);
        assert!(exported_info.has_audio);
        assert_eq!(exported_info.width, Some(320));
        assert_eq!(exported_info.height, Some(180));
        assert!(
            (exported_info.duration - clip_duration).abs() < 0.35,
            "exported duration={} expected~={}",
            exported_info.duration,
            clip_duration
        );
        assert!(
            Path::new(&request.output_path).is_file(),
            "output path should exist"
        );
    }
}
