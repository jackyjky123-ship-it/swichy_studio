//! Offscreen `wgpu` RGBA8 frame capture piped directly into FFmpeg stdin
//! (`rawvideo` `-pix_fmt rgba -i pipe:0`), muxed with deduplicated timeline audio.
//!
//! Renders ALL timeline layer types in sequencer channel order (bottom-to-top):
//! - `Color` solid fills
//! - `Motion` declarative `MotionScene`s (with clip transform, 29-preset transitions,
//!   live GPU visual modifiers, AND crisp `cosmic-text` text layers)
//! - `Movie` video clips (fast sequential FFmpeg rawvideo reader with seek fallback)
//! - `Image` static image clips (cached RGBA8 decode)
//! - `Text` clip-level caption/title overlays (`cosmic-text` with valign/align,
//!   transform x/y/scale/opacity, outline, shadow, background box, and transitions)
//!
//! Audio guarantees:
//! - Reuses `collect_export_audio_clips` so linked Video+Audio pairs are NEVER
//!   double-mixed (+6 dB distortion / comb filtering) and unlinked video clips
//!   keep their embedded audio.
//! - Normalizes every clip to 48 kHz stereo `fltp` BEFORE trimming/delaying,
//!   pads/trims master mix to exact frame duration, and outputs `-ar 48000 -ac 2` AAC.

use crate::ffmpeg::{
    build_audio_chain, build_master_audio_mix, collect_export_audio_clips,
    compute_export_frame_count, effective_timeline_duration, format_rate, resolve_clip_path,
    DEFAULT_EXPORT_CRF,
};
use crate::ExportError;
use anakot_core::{
    channel_of_track, eval_easing, evaluate_clip_property_at, evaluate_motion_blur_modifiers,
    evaluate_scene, evaluate_vector_clip_at, evaluate_visual_modifiers_at, infer_strip_type,
    migrate_paint_clip, migrate_shape_clip, migrate_text_clip, resolve_background_for_clip,
    BlendMode, Clip, ClipTransitions, EvaluatedPrimitiveKind, ExportProgress, ExportStatus,
    MotionScene, ProjectManifest, SceneStore, StripType, TextAlign as CoreTextAlign,
    TextValign as CoreTextValign, TrackKind, TransitionPlacement, TransitionPreset,
};
use anakot_gpu::{
    ActiveTransitionPreset, GpuContext, OffscreenTarget, PaintOnionSkinFlags, StageCompositor,
    UiBatchRenderer, UiRect,
};
use anakot_media::video_decoder::{decode_media_frame_rgba, probe_video_stream_info, DecodedVideoFrame};
use anakot_media::waveform::ffmpeg_binary;
use anakot_ui::{TextAlign, TextRenderer, TextStyle};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};

const EXPORT_MEDIA_TEX_KEY: &str = "__export_media__";

/// Options for piping headless `wgpu` frames into FFmpeg.
#[derive(Debug, Clone)]
pub struct PipeExportOptions {
    pub project_root: String,
    pub output_path: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub crf: u8,
}

impl PipeExportOptions {
    pub fn from_manifest(manifest: &ProjectManifest, output_path: impl Into<String>) -> Self {
        Self {
            project_root: manifest.root_dir.clone(),
            output_path: output_path.into(),
            width: manifest.width.max(2),
            height: manifest.height.max(2),
            fps: if manifest.fps.is_finite() && manifest.fps > 0.0 {
                manifest.fps
            } else {
                30.0
            },
            crf: DEFAULT_EXPORT_CRF,
        }
    }
}

/// Validate [`PipeExportOptions`] before initializing GPU or spawning FFmpeg.
pub fn validate_pipe_export_options(options: &PipeExportOptions) -> Result<(), ExportError> {
    if options.output_path.trim().is_empty() {
        return Err(ExportError::InvalidRequest(
            "outputPath cannot be empty".to_string(),
        ));
    }
    if options.width < 2
        || options.height < 2
        || !options.width.is_multiple_of(2)
        || !options.height.is_multiple_of(2)
    {
        return Err(ExportError::InvalidRequest(format!(
            "export dimensions must be even and >= 2 for yuv420p/libx264 (got {}x{})",
            options.width, options.height
        )));
    }
    if !options.fps.is_finite() || options.fps <= 0.0 {
        return Err(ExportError::InvalidRequest(format!(
            "export fps must be finite and positive (got {})",
            options.fps
        )));
    }
    Ok(())
}

/// Select the top-most visible [`MotionScene`] clip at `time_sec`, skipping
/// hidden tracks and prioritizing higher sequencer `channel`.
pub fn select_active_motion_clip<'a>(
    manifest: &'a ProjectManifest,
    scenes: &'a BTreeMap<String, MotionScene>,
    time_sec: f64,
) -> Option<(&'a Clip, &'a MotionScene)> {
    manifest
        .clips
        .iter()
        .filter(|c| c.muted != Some(true) && time_sec >= c.timeline_start && time_sec < c.timeline_end())
        .filter_map(|c| {
            let track = manifest.tracks.iter().find(|t| t.id == c.track_id);
            if track.is_some_and(|t| t.hidden) {
                return None;
            }
            let channel = track
                .map(|t| channel_of_track(t, &manifest.tracks))
                .unwrap_or(1);
            let path = c.motion_path()?;
            let scene = scenes.get(path)?;
            Some((channel, c, scene))
        })
        .max_by(|(ch_a, a, _), (ch_b, b, _)| {
            ch_a.cmp(ch_b)
                .then_with(|| a.timeline_start.total_cmp(&b.timeline_start))
                .then_with(|| a.id.cmp(&b.id))
        })
        .map(|(_, clip, scene)| (clip, scene))
}

/// Build FFmpeg arguments that read raw RGBA8 frames from stdin (`pipe:0`) and
/// mux deduplicated timeline audio normalized to 48 kHz stereo AAC.
pub fn build_rawvideo_pipe_args(
    manifest: &ProjectManifest,
    options: &PipeExportOptions,
) -> Vec<String> {
    let width = options.width.max(2);
    let height = options.height.max(2);
    let fps_text = format_rate(options.fps);
    let total = effective_timeline_duration(manifest);
    let total_frames = compute_export_frame_count(total, options.fps);
    let exact_dur = total_frames as f64 / options.fps;
    let crf = options.crf.clamp(0, 51);

    let mut args = vec![
        "-y".to_string(),
        "-hide_banner".to_string(),
        "-nostats".to_string(),
        "-f".to_string(),
        "rawvideo".to_string(),
        "-pix_fmt".to_string(),
        "rgba".to_string(),
        "-s".to_string(),
        format!("{width}x{height}"),
        "-r".to_string(),
        fps_text.clone(),
        "-i".to_string(),
        "pipe:0".to_string(),
    ];

    let mut filter_parts = Vec::new();
    let mut audio_labels = Vec::new();

    for (idx, (clip, resolved)) in collect_export_audio_clips(manifest, &options.project_root)
        .into_iter()
        .enumerate()
    {
        let input_idx = idx + 1;
        args.push("-i".to_string());
        args.push(resolved.to_string_lossy().into_owned());
        let lbl = format!("a_{idx}");
        filter_parts.push(format!(
            "{}[{lbl}]",
            build_audio_chain(&format!("[{input_idx}:a]"), clip)
        ));
        audio_labels.push(lbl);
    }

    let has_audio = if let Some(mix) = build_master_audio_mix(&audio_labels, exact_dur) {
        filter_parts.push(mix);
        true
    } else {
        false
    };

    if has_audio {
        args.push("-filter_complex".to_string());
        args.push(filter_parts.join(";"));
        args.push("-map".to_string());
        args.push("0:v".to_string());
        args.push("-map".to_string());
        args.push("[aout]".to_string());
    } else {
        args.push("-map".to_string());
        args.push("0:v".to_string());
    }

    args.extend([
        "-c:v".to_string(),
        "libx264".to_string(),
        "-preset".to_string(),
        "medium".to_string(),
        "-crf".to_string(),
        crf.to_string(),
        "-pix_fmt".to_string(),
        "yuv420p".to_string(),
        "-vsync".to_string(),
        "cfr".to_string(),
        "-r".to_string(),
        fps_text,
    ]);
    if has_audio {
        args.extend([
            "-c:a".to_string(),
            "aac".to_string(),
            "-ar".to_string(),
            "48000".to_string(),
            "-ac".to_string(),
            "2".to_string(),
            "-b:a".to_string(),
            "192k".to_string(),
        ]);
    }
    args.extend([
        "-movflags".to_string(),
        "+faststart".to_string(),
        options.output_path.clone(),
    ]);
    args
}

fn active_transition_for_clip(clip: &Clip, local_time: f64) -> Option<ActiveTransitionPreset> {
    let tr = ClipTransitions::from_clip(clip);
    if tr.intro != TransitionPreset::None && tr.intro_duration > 1e-6 && local_time < tr.intro_duration
    {
        let raw = (local_time / tr.intro_duration).clamp(0.0, 1.0);
        let eased = eval_easing(tr.intro_easing, raw).clamp(0.0, 1.0) as f32;
        return Some(ActiveTransitionPreset {
            preset: tr.intro,
            placement: TransitionPlacement::Intro,
            progress: eased,
        });
    }
    let remaining = (clip.duration - local_time).max(0.0);
    if tr.outro != TransitionPreset::None && tr.outro_duration > 1e-6 && remaining < tr.outro_duration
    {
        let raw = (remaining / tr.outro_duration).clamp(0.0, 1.0);
        let eased = eval_easing(tr.outro_easing, raw).clamp(0.0, 1.0) as f32;
        return Some(ActiveTransitionPreset {
            preset: tr.outro,
            placement: TransitionPlacement::Outro,
            progress: eased,
        });
    }
    None
}

#[allow(dead_code)]
fn parse_hex_rgba(raw: &str, fallback: [f32; 4]) -> [f32; 4] {
    let hex = raw.trim().trim_start_matches('#');
    match hex.len() {
        6 => {
            if let Ok(rgb) = u32::from_str_radix(hex, 16) {
                let r = ((rgb >> 16) & 0xFF) as f32 / 255.0;
                let g = ((rgb >> 8) & 0xFF) as f32 / 255.0;
                let b = (rgb & 0xFF) as f32 / 255.0;
                return [r, g, b, 1.0];
            }
        }
        8 => {
            if let Ok(rgba) = u32::from_str_radix(hex, 16) {
                let r = ((rgba >> 24) & 0xFF) as f32 / 255.0;
                let g = ((rgba >> 16) & 0xFF) as f32 / 255.0;
                let b = ((rgba >> 8) & 0xFF) as f32 / 255.0;
                let a = (rgba & 0xFF) as f32 / 255.0;
                return [r, g, b, a];
            }
        }
        _ => {}
    }
    fallback
}

/// Fast sequential video frame reader for Movie clips during export.
/// Spawns one FFmpeg rawvideo stdout pipe per clip and holds the last decoded
/// frame if the clip extends slightly past EOF so no frames are ever dropped.
struct ExportVideoReader {
    width: u32,
    height: u32,
    fps: f64,
    next_frame_idx: usize,
    child: Child,
    stdout: BufReader<ChildStdout>,
    last_frame: Option<Vec<u8>>,
    eof: bool,
}

impl ExportVideoReader {
    fn spawn(
        ffmpeg: &Path,
        path: &Path,
        start_sec: f64,
        fps: f64,
        max_w: u32,
        max_h: u32,
    ) -> Option<Self> {
        let info = probe_video_stream_info(path).ok()?;
        let src_w = info.display_width.max(2) as f64;
        let src_h = info.display_height.max(2) as f64;
        let scale = (max_w as f64 / src_w).min(max_h as f64 / src_h).min(1.0);
        let mut out_w = ((src_w * scale).round() as u32).max(2);
        let mut out_h = ((src_h * scale).round() as u32).max(2);
        if !out_w.is_multiple_of(2) {
            out_w = (out_w - 1).max(2);
        }
        if !out_h.is_multiple_of(2) {
            out_h = (out_h - 1).max(2);
        }

        let safe_start = if start_sec.is_finite() {
            start_sec.max(0.0)
        } else {
            0.0
        };
        let safe_fps = if fps.is_finite() && fps > 0.0 {
            fps
        } else {
            30.0
        };

        let mut cmd = Command::new(ffmpeg);
        cmd.args(["-v", "error"]);
        if safe_start > 1e-4 {
            cmd.args(["-ss", &format!("{safe_start:.4}")]);
        }
        let mut child = cmd
            .arg("-i")
            .arg(path)
            .args([
                "-an",
                "-sn",
                "-dn",
                "-vf",
                &format!("fps={safe_fps:.4},scale={out_w}:{out_h}:flags=lanczos"),
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "pipe:1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;

        let stdout = child.stdout.take()?;
        let frame_bytes = (out_w as usize) * (out_h as usize) * 4;
        Some(Self {
            width: out_w,
            height: out_h,
            fps: safe_fps,
            next_frame_idx: 0,
            child,
            stdout: BufReader::with_capacity(frame_bytes.clamp(65_536, 4 * 1024 * 1024), stdout),
            last_frame: None,
            eof: false,
        })
    }

    fn read_frame_at(&mut self, local_frame_idx: usize) -> Option<(u32, u32, &[u8])> {
        let frame_bytes = (self.width as usize) * (self.height as usize) * 4;
        while !self.eof && self.next_frame_idx <= local_frame_idx {
            let mut buf = vec![0u8; frame_bytes];
            match self.stdout.read_exact(&mut buf) {
                Ok(()) => {
                    self.last_frame = Some(buf);
                    self.next_frame_idx += 1;
                }
                Err(_) => {
                    self.eof = true;
                    break;
                }
            }
        }
        let data = self.last_frame.as_deref()?;
        Some((self.width, self.height, data))
    }
}

impl Drop for ExportVideoReader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn eval_clip_scale_xy(clip: &Clip, local_t: f64) -> (f64, f64) {
    let base_scale = evaluate_clip_property_at(clip, "transform.scale", local_t)
        .unwrap_or(clip.transform.scale);
    let sx = evaluate_clip_property_at(clip, "transform.scaleX", local_t)
        .or_else(|| evaluate_clip_property_at(clip, "transform.scale_x", local_t))
        .or(clip.transform.scale_x)
        .unwrap_or(base_scale);
    let sy = evaluate_clip_property_at(clip, "transform.scaleY", local_t)
        .or_else(|| evaluate_clip_property_at(clip, "transform.scale_y", local_t))
        .or(clip.transform.scale_y)
        .unwrap_or(base_scale);
    (sx.max(0.05), sy.max(0.05))
}

#[allow(clippy::too_many_arguments)]
fn draw_motion_scene_text_overlay(
    overlay: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    clip: &Clip,
    scene: &MotionScene,
    local_t: f64,
    transition: Option<ActiveTransitionPreset>,
    stage_w: f32,
    stage_h: f32,
) {
    let frame = evaluate_scene(scene, local_t);
    let sx = stage_w / frame.width.max(1) as f32;
    let sy = stage_h / frame.height.max(1) as f32;

    let clip_opacity = evaluate_clip_property_at(clip, "transform.opacity", local_t)
        .unwrap_or(clip.transform.opacity) as f32;
    let clip_dx = (evaluate_clip_property_at(clip, "transform.x", local_t)
        .unwrap_or(clip.transform.x) as f32)
        * sx;
    let clip_dy = (evaluate_clip_property_at(clip, "transform.y", local_t)
        .unwrap_or(clip.transform.y) as f32)
        * sy;
    let (trans_alpha, trans_dx, trans_dy) = match transition {
        None => (1.0_f32, 0.0_f32, 0.0_f32),
        Some(tr) => tr
            .preset
            .evaluate_overlay_transform(tr.progress, stage_w, stage_h),
    };

    for prim in &frame.primitives {
        if let EvaluatedPrimitiveKind::Text {
            content,
            font_size,
            color,
            font_weight,
            align,
            line_height,
        } = &prim.kind
        {
            let rx = prim.bounds[0] * sx + trans_dx + clip_dx;
            let ry = prim.bounds[1] * sy + trans_dy + clip_dy;
            let rw = (prim.bounds[2] * sx).max(20.0);
            let rh = (prim.bounds[3] * sy).max(16.0);
            let scaled_fs = (*font_size * sy * prim.scale[1]).clamp(8.0, 240.0);
            let scaled_lh = (scaled_fs * *line_height).max(scaled_fs + 2.0);
            let mut col = *color;
            col[3] *= prim.opacity * clip_opacity * trans_alpha;
            if col[3] <= 0.01 {
                continue;
            }
            let ui_align = match align {
                CoreTextAlign::Left => TextAlign::Left,
                CoreTextAlign::Center => TextAlign::Center,
                CoreTextAlign::Right => TextAlign::Right,
            };
            text.draw_stage_text(
                overlay,
                UiRect::new(rx, ry, rw, rh),
                content,
                TextStyle {
                    font_size: scaled_fs,
                    line_height: scaled_lh,
                    color: col,
                    bold: *font_weight >= 600,
                    monospace: false,
                    align: ui_align,
                },
            );
        }
    }
}

#[allow(dead_code, clippy::too_many_arguments)]
fn draw_clip_text_overlay(
    overlay: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    clip: &Clip,
    local_t: f64,
    transition: Option<ActiveTransitionPreset>,
    stage_w: f32,
    stage_h: f32,
    manifest_w: u32,
    manifest_h: u32,
) {
    let Some(txt) = &clip.text else {
        return;
    };
    if txt.text.trim().is_empty() {
        return;
    }
    let base_op = evaluate_clip_property_at(clip, "transform.opacity", local_t)
        .unwrap_or(clip.transform.opacity) as f32;
    let (trans_alpha, trans_dx, trans_dy) = match transition {
        None => (1.0_f32, 0.0_f32, 0.0_f32),
        Some(tr) => tr
            .preset
            .evaluate_overlay_transform(tr.progress, stage_w, stage_h),
    };
    let clip_op = (base_op * trans_alpha).clamp(0.0, 1.0);
    if clip_op <= 0.01 {
        return;
    }

    let sx = stage_w / manifest_w.max(1) as f32;
    let sy = stage_h / manifest_h.max(1) as f32;
    let dx = (evaluate_clip_property_at(clip, "transform.x", local_t)
        .unwrap_or(clip.transform.x) as f32)
        * sx
        + trans_dx;
    let dy = (evaluate_clip_property_at(clip, "transform.y", local_t)
        .unwrap_or(clip.transform.y) as f32)
        * sy
        + trans_dy;
    let (_, scale_y) = eval_clip_scale_xy(clip, local_t);
    let scaled_fs = (txt.size as f32 * sy * scale_y as f32).clamp(11.0, 240.0);
    let scaled_lh = (scaled_fs * 1.2).max(scaled_fs + 2.0);
    let ui_align = match txt.align {
        CoreTextAlign::Left => TextAlign::Left,
        CoreTextAlign::Center => TextAlign::Center,
        CoreTextAlign::Right => TextAlign::Right,
    };
    let is_mono = txt
        .font_family
        .as_deref()
        .is_some_and(|f| f.eq_ignore_ascii_case("monospace"));
    let is_bold = txt.bold.unwrap_or(true);
    let mut fg = parse_hex_rgba(&txt.color, [1.0, 1.0, 1.0, 1.0]);
    fg[3] *= clip_op;

    let y_frac = match txt.valign {
        Some(CoreTextValign::Top) => 0.08,
        Some(CoreTextValign::Middle) => 0.42,
        Some(CoreTextValign::Bottom) | None => 0.72,
    };
    let box_w = (stage_w * 0.84).max(40.0);
    let box_h = (stage_h * 0.24).max(scaled_lh + 8.0);
    let box_r = UiRect::new(stage_w * 0.08 + dx, stage_h * y_frac + dy, box_w, box_h);
    let style = TextStyle {
        font_size: scaled_fs,
        line_height: scaled_lh,
        color: fg,
        bold: is_bold,
        monospace: is_mono,
        align: ui_align,
    };

    if txt.box_enabled.unwrap_or(false) {
        let pad = txt.box_margin.unwrap_or(10.0) as f32 * sy.max(0.5);
        let measured_h = text.measure_wrapped_height(&txt.text, (box_r.w - pad * 2.0).max(16.0), style);
        let bg_r = UiRect::new(
            box_r.x - pad * 0.5,
            box_r.y - pad * 0.5,
            box_r.w + pad,
            (measured_h + pad).min(box_r.h + pad),
        );
        let mut bg_col = txt
            .box_color
            .as_deref()
            .map(|c| parse_hex_rgba(c, [0.09, 0.09, 0.14, 0.82]))
            .unwrap_or([0.09, 0.09, 0.14, 0.82]);
        bg_col[3] *= 0.85 * clip_op;
        overlay.push_rounded_rect(bg_r, bg_col, 6.0, [0.0; 4], 0.0);
    }

    if let Some(sh) = &txt.shadow {
        let mut sh_col = parse_hex_rgba(&sh.color, [0.0, 0.0, 0.0, 0.75]);
        sh_col[3] *= 0.72 * clip_op;
        let sdx = (sh.dx as f32 * sx).clamp(-16.0, 16.0);
        let sdy = (sh.dy as f32 * sy).clamp(-16.0, 16.0);
        text.draw_stage_text(
            overlay,
            UiRect::new(box_r.x + sdx, box_r.y + sdy, box_r.w, box_r.h),
            &txt.text,
            TextStyle {
                color: sh_col,
                ..style
            },
        );
    }

    if let Some(out) = &txt.outline {
        let mut out_col = parse_hex_rgba(&out.color, [0.067, 0.067, 0.106, 1.0]);
        out_col[3] *= clip_op;
        let ow = (out.width as f32 * sy).clamp(1.0, 6.0);
        for (ox, oy) in [(-ow, 0.0), (ow, 0.0), (0.0, -ow), (0.0, ow)] {
            text.draw_stage_text(
                overlay,
                UiRect::new(box_r.x + ox, box_r.y + oy, box_r.w, box_r.h),
                &txt.text,
                TextStyle {
                    color: out_col,
                    ..style
                },
            );
        }
    }

    text.draw_stage_text(overlay, box_r, &txt.text, style);
}

/// Render all timeline frames headlessly via `anakot-gpu` (`StageCompositor` +
/// `UiBatchRenderer` + `TextRenderer`) and pipe raw RGBA8 frames directly into
/// FFmpeg to produce a frame-exact H.264/AAC MP4.
pub fn export_timeline_with_wgpu_pipe<F>(
    manifest: &ProjectManifest,
    scenes: &BTreeMap<String, MotionScene>,
    options: &PipeExportOptions,
    mut on_progress: F,
) -> Result<String, ExportError>
where
    F: FnMut(ExportProgress),
{
    validate_pipe_export_options(options)?;
    let ffmpeg = ffmpeg_binary()?;
    let ctx = GpuContext::new_headless()?;
    let target: OffscreenTarget =
        ctx.create_offscreen_target_with_format(options.width, options.height, wgpu::TextureFormat::Rgba8Unorm);
    let mut compositor = StageCompositor::new(&ctx, target.format);
    let mut overlay_ui = UiBatchRenderer::new(&ctx, target.format);
    let mut text = TextRenderer::new();
    let mut atlas_ver = 0_u64;

    let total = effective_timeline_duration(manifest);
    let fps = options.fps;
    let total_frames = compute_export_frame_count(total, fps);

    if let Some(parent) = Path::new(&options.output_path).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    on_progress(ExportProgress {
        percent: 0.0,
        current_time_sec: 0.0,
        total_duration_sec: total,
        status: ExportStatus::Preparing,
        message: Some("Starting offscreen wgpu -> FFmpeg pipe".to_string()),
        output_path: None,
    });

    let args = build_rawvideo_pipe_args(manifest, options);
    let mut child = Command::new(&ffmpeg)
        .args(&args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;

    // Drain FFmpeg stderr concurrently so multi-second exports never deadlock
    // on the OS pipe buffer.
    let stderr = child.stderr.take();
    let stderr_thread = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut err) = stderr {
            let _ = err.read_to_string(&mut buf);
        }
        buf
    });

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| ExportError::Ffmpeg("failed to open ffmpeg stdin pipe".to_string()))?;

    let mut video_readers: HashMap<String, Option<ExportVideoReader>> = HashMap::new();
    let mut image_cache: HashMap<PathBuf, Option<DecodedVideoFrame>> = HashMap::new();
    let mut write_err: Option<std::io::Error> = None;

    for frame_idx in 0..total_frames {
        let t = frame_idx as f64 / fps;

        render_export_frame_to_target(
            &ctx,
            &target,
            &mut compositor,
            &mut overlay_ui,
            &mut text,
            &mut atlas_ver,
            manifest,
            scenes,
            options,
            Some(&ffmpeg),
            &mut video_readers,
            &mut image_cache,
            t,
        );
        let rgba = ctx.readback_rgba8(&target)?;

        if let Err(err) = stdin.write_all(&rgba) {
            write_err = Some(err);
            break;
        }

        let pct = (((frame_idx + 1) as f64 / total_frames as f64) * 99.0).clamp(0.0, 99.0);
        on_progress(ExportProgress {
            percent: pct,
            current_time_sec: t,
            total_duration_sec: total,
            status: ExportStatus::Encoding,
            message: None,
            output_path: None,
        });
    }

    drop(video_readers);
    drop(stdin);
    let status = child.wait()?;
    let stderr_output = stderr_thread.join().unwrap_or_default();

    if !status.success() {
        let msg = stderr_output.trim().to_string();
        on_progress(ExportProgress {
            percent: 0.0,
            current_time_sec: 0.0,
            total_duration_sec: total,
            status: ExportStatus::Failed,
            message: Some(msg.clone()),
            output_path: None,
        });
        return Err(ExportError::Ffmpeg(msg));
    }

    if let Some(err) = write_err {
        return Err(ExportError::Io(err));
    }

    on_progress(ExportProgress {
        percent: 100.0,
        current_time_sec: total,
        total_duration_sec: total,
        status: ExportStatus::Completed,
        message: Some("wgpu pipe export complete".to_string()),
        output_path: Some(options.output_path.clone()),
    });
    Ok(options.output_path.clone())
}

/// Render a single timeline frame at timestamp `t` into `target`:
/// 1. Clear target to opaque black (so shapes-only or empty frames start clean).
/// 2. Composite active visible base visual layer(s) (`Color`, `Motion`, `Movie`, `Image`)
///    in ascending channel order — explicitly excluding `StripType::Shape` so shapes never
///    hide lower video/image/motion layers.
/// 3. Composite active visible `StripType::Shape` clips above the active base visual
///    (or all active visible shapes when no base visual is active) in ascending channel
///    order via the shared `build_shape_motion_scene` helper with `clear_background = false`.
/// 4. Composite text overlays (`MotionScene` text + `Text` clips) last on top.
#[allow(clippy::too_many_arguments)]
fn render_export_frame_to_target(
    ctx: &GpuContext,
    target: &OffscreenTarget,
    compositor: &mut StageCompositor,
    overlay_ui: &mut UiBatchRenderer,
    text: &mut TextRenderer,
    atlas_ver: &mut u64,
    manifest: &ProjectManifest,
    scenes: &BTreeMap<String, MotionScene>,
    options: &PipeExportOptions,
    ffmpeg: Option<&Path>,
    video_readers: &mut HashMap<String, Option<ExportVideoReader>>,
    image_cache: &mut HashMap<PathBuf, Option<DecodedVideoFrame>>,
    t: f64,
) {
    let width = options.width;
    let height = options.height;
    let fps = options.fps;
    let stage_w = width as f32;
    let stage_h = height as f32;

    // Collect all visible visual clips active at `t`, ordered bottom-to-top by channel.
    let mut active_clips: Vec<(i32, &Clip)> = manifest
        .clips
        .iter()
        .filter(|c| c.muted != Some(true) && t >= c.timeline_start && t < c.timeline_end())
        .filter_map(|c| {
            let track = manifest.tracks.iter().find(|tr| tr.id == c.track_id);
            if track.is_some_and(|tr| tr.hidden) {
                return None;
            }
            let st = c.strip_type.unwrap_or_else(|| infer_strip_type(c));
            if c.kind == TrackKind::Audio || st == StripType::Sound {
                return None;
            }
            let ch = track
                .map(|tr| channel_of_track(tr, &manifest.tracks))
                .unwrap_or(1);
            Some((ch, c))
        })
        .collect();
    active_clips.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.timeline_start.total_cmp(&b.1.timeline_start))
            .then_with(|| a.1.id.cmp(&b.1.id))
    });

    // Clear target frame to opaque black first and reset compositor per-frame rings.
    let mut encoder = ctx
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("export-frame-encoder"),
        });
    compositor.begin_frame();
    compositor.clear_stage(&mut encoder, target, [0.0, 0.0, 0.0, 1.0]);

    // Track text overlays to draw cleanly over the rendered visuals.
    text.begin_frame();
    overlay_ui.begin_frame(stage_w, stage_h, 1.0, t as f32);
    let mut has_overlay_primitives = false;

    // Unified ascending channel-order compositing across all visual clip types:
    // Background, Color, Motion, Movie, Image, Shape, Paint, and Text.
    for &(_ch, clip) in &active_clips {
        let local_t = (t - clip.timeline_start).max(0.0);
        let transition = active_transition_for_clip(clip, local_t);
        let mut modifiers = evaluate_visual_modifiers_at(clip, local_t);
        modifiers.extend(evaluate_motion_blur_modifiers(clip, local_t, manifest.fps));
        let blend_mode = clip.blend_mode.unwrap_or(BlendMode::Normal);
        let st = clip.strip_type.unwrap_or_else(|| infer_strip_type(clip));

        match st {
            StripType::Background | StripType::Color => {
                if let Some(resolved_bg) = resolve_background_for_clip(clip, local_t) {
                    let dx = evaluate_clip_property_at(clip, "transform.x", local_t)
                        .unwrap_or(clip.transform.x) as f32;
                    let dy = evaluate_clip_property_at(clip, "transform.y", local_t)
                        .unwrap_or(clip.transform.y) as f32;
                    let (sx, sy) = eval_clip_scale_xy(clip, local_t);
                    let rot = evaluate_clip_property_at(clip, "transform.rotation", local_t)
                        .unwrap_or(clip.transform.rotation) as f32;
                    let op = evaluate_clip_property_at(clip, "transform.opacity", local_t)
                        .unwrap_or(clip.transform.opacity)
                        .clamp(0.0, 1.0) as f32;
                    compositor.render_background_layer(
                        ctx,
                        &mut encoder,
                        target,
                        &resolved_bg,
                        manifest.width,
                        manifest.height,
                        [dx, dy],
                        [sx as f32, sy as f32],
                        rot,
                        op,
                        blend_mode,
                        transition,
                        &modifiers,
                    );
                }
            }
            StripType::Motion => {
                if let Some(scene) = clip.motion_path().and_then(|p| scenes.get(p)) {
                    let dx = evaluate_clip_property_at(clip, "transform.x", local_t)
                        .unwrap_or(clip.transform.x) as f32;
                    let dy = evaluate_clip_property_at(clip, "transform.y", local_t)
                        .unwrap_or(clip.transform.y) as f32;
                    let (sx, sy) = eval_clip_scale_xy(clip, local_t);
                    let op = evaluate_clip_property_at(clip, "transform.opacity", local_t)
                        .unwrap_or(clip.transform.opacity)
                        .clamp(0.0, 1.0) as f32;
                    compositor.render_scene_layer_with_blend(
                        ctx,
                        &mut encoder,
                        target,
                        scene,
                        local_t,
                        [dx, dy],
                        [sx as f32, sy as f32],
                        op,
                        blend_mode,
                        transition,
                        &modifiers,
                        false,
                    );
                    draw_motion_scene_text_overlay(
                        overlay_ui,
                        text,
                        clip,
                        scene,
                        local_t,
                        transition,
                        stage_w,
                        stage_h,
                    );
                    has_overlay_primitives = true;
                }
            }
            StripType::Movie | StripType::Image => {
                let Some(src) = clip.source_path.as_deref().filter(|s| !s.trim().is_empty())
                else {
                    continue;
                };
                let resolved = resolve_clip_path(&options.project_root, src);
                if !resolved.is_file() {
                    continue;
                }
                let offset_xy = [
                    evaluate_clip_property_at(clip, "transform.x", local_t)
                        .unwrap_or(clip.transform.x),
                    evaluate_clip_property_at(clip, "transform.y", local_t)
                        .unwrap_or(clip.transform.y),
                ];
                let (sx, sy) = eval_clip_scale_xy(clip, local_t);
                let flip_x = if clip.flip_x == Some(true) { -1.0 } else { 1.0 };
                let flip_y = if clip.flip_y == Some(true) { -1.0 } else { 1.0 };
                let rotation_deg = evaluate_clip_property_at(clip, "transform.rotation", local_t)
                    .unwrap_or(clip.transform.rotation);
                let opacity = evaluate_clip_property_at(clip, "transform.opacity", local_t)
                    .unwrap_or(clip.transform.opacity)
                    .clamp(0.0, 1.0);
                let tex_key = format!("{EXPORT_MEDIA_TEX_KEY}_{}", clip.id);

                if st == StripType::Image {
                    let cached = image_cache.entry(resolved.clone()).or_insert_with(|| {
                        decode_media_frame_rgba(&resolved, 0.0, true, width.max(height)).ok()
                    });
                    if let Some(frame) = cached {
                        compositor.upload_media_frame(
                            ctx,
                            &tex_key,
                            frame.width,
                            frame.height,
                            &frame.rgba,
                        );
                        compositor.render_media_layer_with_blend(
                            ctx,
                            &mut encoder,
                            target,
                            &tex_key,
                            frame.width,
                            frame.height,
                            width,
                            height,
                            local_t,
                            offset_xy,
                            [sx * flip_x, sy * flip_y],
                            rotation_deg,
                            opacity,
                            blend_mode,
                            transition,
                            &modifiers,
                            false,
                        );
                    }
                } else {
                    let source_t = if clip.reverse_frames == Some(true) {
                        (clip.source_in + (clip.duration - local_t)).max(0.0)
                    } else {
                        (clip.source_in + local_t).max(0.0)
                    };
                    let uploaded = if clip.reverse_frames == Some(true) {
                        decode_media_frame_rgba(&resolved, source_t, false, width.max(height))
                            .ok()
                            .map(|f| {
                                compositor.upload_media_frame(
                                    ctx,
                                    &tex_key,
                                    f.width,
                                    f.height,
                                    &f.rgba,
                                );
                                (f.width, f.height)
                            })
                    } else if let Some(ffmpeg_bin) = ffmpeg {
                        let reader_opt = video_readers
                            .entry(clip.id.clone())
                            .or_insert_with(|| {
                                ExportVideoReader::spawn(
                                    ffmpeg_bin,
                                    &resolved,
                                    clip.source_in.max(0.0),
                                    fps,
                                    width,
                                    height,
                                )
                            });
                        reader_opt.as_mut().and_then(|reader| {
                            let local_idx = (local_t * reader.fps).round().max(0.0) as usize;
                            reader.read_frame_at(local_idx).map(|(fw, fh, rgba)| {
                                compositor.upload_media_frame(
                                    ctx,
                                    &tex_key,
                                    fw,
                                    fh,
                                    rgba,
                                );
                                (fw, fh)
                            })
                        })
                    } else {
                        None
                    };
                    if let Some((fw, fh)) = uploaded {
                        compositor.render_media_layer_with_blend(
                            ctx,
                            &mut encoder,
                            target,
                            &tex_key,
                            fw,
                            fh,
                            width,
                            height,
                            local_t,
                            offset_xy,
                            [sx * flip_x, sy * flip_y],
                            rotation_deg,
                            opacity,
                            blend_mode,
                            transition,
                            &modifiers,
                            false,
                        );
                    }
                }
            }
            StripType::Shape => {
                let dx = evaluate_clip_property_at(clip, "transform.x", local_t)
                    .unwrap_or(clip.transform.x);
                let dy = evaluate_clip_property_at(clip, "transform.y", local_t)
                    .unwrap_or(clip.transform.y);
                let (sx, sy) = eval_clip_scale_xy(clip, local_t);
                let flip_x = if clip.flip_x == Some(true) { -1.0 } else { 1.0 };
                let flip_y = if clip.flip_y == Some(true) { -1.0 } else { 1.0 };
                let rot = evaluate_clip_property_at(clip, "transform.rotation", local_t)
                    .unwrap_or(clip.transform.rotation);
                let op = evaluate_clip_property_at(clip, "transform.opacity", local_t)
                    .unwrap_or(clip.transform.opacity)
                    .clamp(0.0, 1.0);
                if clip.vector.is_some() {
                    if let Some(evaluated) =
                        evaluate_vector_clip_at(clip, &manifest.scene, local_t)
                    {
                        let underlay_buf =
                            if anakot_gpu::vector_raster::effects::evaluated_needs_stage_underlay(
                                &manifest.scene,
                                &evaluated,
                            ) {
                                ctx.queue().submit([encoder.finish()]);
                                encoder = ctx.device().create_command_encoder(
                                    &wgpu::CommandEncoderDescriptor {
                                        label: Some("export-frame-encoder"),
                                    },
                                );
                                ctx.readback_rgba8(target).ok()
                            } else {
                                None
                            };
                        let stage_underlay = underlay_buf
                            .as_deref()
                            .map(|buf| (buf, target.width, target.height));
                        compositor.render_vector_layer_with_underlay(
                            ctx,
                            &mut encoder,
                            target,
                            &clip.id,
                            clip,
                            &manifest.scene,
                            &evaluated,
                            manifest.width,
                            manifest.height,
                            local_t,
                            [dx, dy],
                            [sx * flip_x, sy * flip_y],
                            rot,
                            op,
                            blend_mode,
                            transition,
                            &modifiers,
                            PaintOnionSkinFlags::NONE,
                            Some(Path::new(&options.project_root)),
                            stage_underlay,
                        );
                    }
                } else if clip.shape.is_some() {
                    let mut tmp_scene = SceneStore::default();
                    let mut tmp_clip = clip.clone();
                    if let Some(root_id) = migrate_shape_clip(&tmp_clip, &mut tmp_scene) {
                        tmp_clip.vector = Some(root_id);
                        if let Some(evaluated) =
                            evaluate_vector_clip_at(&tmp_clip, &tmp_scene, local_t)
                        {
                            compositor.render_vector_layer_with_underlay(
                                ctx,
                                &mut encoder,
                                target,
                                &clip.id,
                                &tmp_clip,
                                &tmp_scene,
                                &evaluated,
                                manifest.width,
                                manifest.height,
                                local_t,
                                [dx, dy],
                                [sx * flip_x, sy * flip_y],
                                rot,
                                op,
                                blend_mode,
                                transition,
                                &modifiers,
                                PaintOnionSkinFlags::NONE,
                                Some(Path::new(&options.project_root)),
                                None,
                            );
                        }
                    }
                }
            }
            StripType::Paint => {
                let dx = evaluate_clip_property_at(clip, "transform.x", local_t)
                    .unwrap_or(clip.transform.x);
                let dy = evaluate_clip_property_at(clip, "transform.y", local_t)
                    .unwrap_or(clip.transform.y);
                let (sx, sy) = eval_clip_scale_xy(clip, local_t);
                let flip_x = if clip.flip_x == Some(true) { -1.0 } else { 1.0 };
                let flip_y = if clip.flip_y == Some(true) { -1.0 } else { 1.0 };
                let rot = evaluate_clip_property_at(clip, "transform.rotation", local_t)
                    .unwrap_or(clip.transform.rotation);
                let op = evaluate_clip_property_at(clip, "transform.opacity", local_t)
                    .unwrap_or(clip.transform.opacity)
                    .clamp(0.0, 1.0);
                if clip.vector.is_some() {
                    if let Some(evaluated) =
                        evaluate_vector_clip_at(clip, &manifest.scene, local_t)
                    {
                        let underlay_buf =
                            if anakot_gpu::vector_raster::effects::evaluated_needs_stage_underlay(
                                &manifest.scene,
                                &evaluated,
                            ) {
                                ctx.queue().submit([encoder.finish()]);
                                encoder = ctx.device().create_command_encoder(
                                    &wgpu::CommandEncoderDescriptor {
                                        label: Some("export-frame-encoder"),
                                    },
                                );
                                ctx.readback_rgba8(target).ok()
                            } else {
                                None
                            };
                        let stage_underlay = underlay_buf
                            .as_deref()
                            .map(|buf| (buf, target.width, target.height));
                        compositor.render_vector_layer_with_underlay(
                            ctx,
                            &mut encoder,
                            target,
                            &clip.id,
                            clip,
                            &manifest.scene,
                            &evaluated,
                            manifest.width,
                            manifest.height,
                            local_t,
                            [dx, dy],
                            [sx * flip_x, sy * flip_y],
                            rot,
                            op,
                            blend_mode,
                            transition,
                            &modifiers,
                            PaintOnionSkinFlags::NONE,
                            Some(Path::new(&options.project_root)),
                            stage_underlay,
                        );
                    }
                } else if clip.paint.is_some() {
                    let mut tmp_scene = SceneStore::default();
                    let mut tmp_clip = clip.clone();
                    if let Some((root_id, cels)) =
                        migrate_paint_clip(&tmp_clip, &mut tmp_scene, manifest.width, manifest.height)
                    {
                        tmp_clip.vector = Some(root_id);
                        tmp_clip.vector_cels = Some(cels);
                        if let Some(evaluated) =
                            evaluate_vector_clip_at(&tmp_clip, &tmp_scene, local_t)
                        {
                            compositor.render_vector_layer_with_underlay(
                                ctx,
                                &mut encoder,
                                target,
                                &clip.id,
                                &tmp_clip,
                                &tmp_scene,
                                &evaluated,
                                manifest.width,
                                manifest.height,
                                local_t,
                                [dx, dy],
                                [sx * flip_x, sy * flip_y],
                                rot,
                                op,
                                blend_mode,
                                transition,
                                &modifiers,
                                PaintOnionSkinFlags::NONE,
                                Some(Path::new(&options.project_root)),
                                None,
                            );
                        }
                    }
                }
            }
            StripType::Text => {
                let dx = evaluate_clip_property_at(clip, "transform.x", local_t)
                    .unwrap_or(clip.transform.x);
                let dy = evaluate_clip_property_at(clip, "transform.y", local_t)
                    .unwrap_or(clip.transform.y);
                let (sx, sy) = eval_clip_scale_xy(clip, local_t);
                let flip_x = if clip.flip_x == Some(true) { -1.0 } else { 1.0 };
                let flip_y = if clip.flip_y == Some(true) { -1.0 } else { 1.0 };
                let rot = evaluate_clip_property_at(clip, "transform.rotation", local_t)
                    .unwrap_or(clip.transform.rotation);
                let op = evaluate_clip_property_at(clip, "transform.opacity", local_t)
                    .unwrap_or(clip.transform.opacity)
                    .clamp(0.0, 1.0);
                if clip.vector.is_some() {
                    if let Some(evaluated) =
                        evaluate_vector_clip_at(clip, &manifest.scene, local_t)
                    {
                        let underlay_buf =
                            if anakot_gpu::vector_raster::effects::evaluated_needs_stage_underlay(
                                &manifest.scene,
                                &evaluated,
                            ) {
                                ctx.queue().submit([encoder.finish()]);
                                encoder = ctx.device().create_command_encoder(
                                    &wgpu::CommandEncoderDescriptor {
                                        label: Some("export-frame-encoder"),
                                    },
                                );
                                ctx.readback_rgba8(target).ok()
                            } else {
                                None
                            };
                        let stage_underlay = underlay_buf
                            .as_deref()
                            .map(|buf| (buf, target.width, target.height));
                        compositor.render_vector_layer_with_underlay(
                            ctx,
                            &mut encoder,
                            target,
                            &clip.id,
                            clip,
                            &manifest.scene,
                            &evaluated,
                            manifest.width,
                            manifest.height,
                            local_t,
                            [dx, dy],
                            [sx * flip_x, sy * flip_y],
                            rot,
                            op,
                            blend_mode,
                            transition,
                            &modifiers,
                            PaintOnionSkinFlags::NONE,
                            Some(Path::new(&options.project_root)),
                            stage_underlay,
                        );
                    }
                } else if clip.text.is_some() {
                    let mut tmp_scene = SceneStore::default();
                    let mut tmp_clip = clip.clone();
                    if let Some(root_id) = migrate_text_clip(
                        &tmp_clip,
                        &mut tmp_scene,
                        manifest.default_font_family.as_deref(),
                    ) {
                        tmp_clip.vector = Some(root_id);
                        if let Some(evaluated) =
                            evaluate_vector_clip_at(&tmp_clip, &tmp_scene, local_t)
                        {
                            compositor.render_vector_layer_with_underlay(
                                ctx,
                                &mut encoder,
                                target,
                                &clip.id,
                                &tmp_clip,
                                &tmp_scene,
                                &evaluated,
                                manifest.width,
                                manifest.height,
                                local_t,
                                [dx, dy],
                                [sx * flip_x, sy * flip_y],
                                rot,
                                op,
                                blend_mode,
                                transition,
                                &modifiers,
                                PaintOnionSkinFlags::NONE,
                                Some(Path::new(&options.project_root)),
                                None,
                            );
                        }
                    }
                }
            }
            _ => {}
        }

        // Also support non-Text clips that carry an attached caption `clip.text` payload.
        if st != StripType::Text && clip.text.is_some() {
            let mut tmp_scene = SceneStore::default();
            let mut tmp_clip = clip.clone();
            if let Some(root_id) = migrate_text_clip(
                &tmp_clip,
                &mut tmp_scene,
                manifest.default_font_family.as_deref(),
            ) {
                tmp_clip.vector = Some(root_id);
                if let Some(evaluated) =
                    evaluate_vector_clip_at(&tmp_clip, &tmp_scene, local_t)
                {
                    let dx = evaluate_clip_property_at(clip, "transform.x", local_t)
                        .unwrap_or(clip.transform.x);
                    let dy = evaluate_clip_property_at(clip, "transform.y", local_t)
                        .unwrap_or(clip.transform.y);
                    let (sx, sy) = eval_clip_scale_xy(clip, local_t);
                    let rot = evaluate_clip_property_at(clip, "transform.rotation", local_t)
                        .unwrap_or(clip.transform.rotation);
                    let op = evaluate_clip_property_at(clip, "transform.opacity", local_t)
                        .unwrap_or(clip.transform.opacity)
                        .clamp(0.0, 1.0);
                    compositor.render_vector_layer_with_underlay(
                        ctx,
                        &mut encoder,
                        target,
                        &format!("{}-caption", clip.id),
                        &tmp_clip,
                        &tmp_scene,
                        &evaluated,
                        manifest.width,
                        manifest.height,
                        local_t,
                        [dx, dy],
                        [sx, sy],
                        rot,
                        op,
                        blend_mode,
                        transition,
                        &modifiers,
                        PaintOnionSkinFlags::NONE,
                        Some(Path::new(&options.project_root)),
                        None,
                    );
                }
            }
        }
    }

    // MotionScene overlay text pass (clip-level Text already composited in GPU channel order above).
    if has_overlay_primitives {
        text.sync_atlas(ctx, overlay_ui, atlas_ver);
        overlay_ui.render(ctx, &mut encoder, &target.view, None);
    }

    ctx.queue().submit(Some(encoder.finish()));
}

#[cfg(test)]
mod tests {
    use super::*;
    use anakot_core::{create_demo_project, TextStripData, Track};

    #[test]
    fn builds_rawvideo_pipe_args_for_wgpu_export() {
        let demo = create_demo_project();
        let opts = PipeExportOptions::from_manifest(&demo.manifest, "/tmp/wgpu_pipe.mp4");
        let args = build_rawvideo_pipe_args(&demo.manifest, &opts);
        assert!(args.contains(&"rawvideo".to_string()));
        assert!(args.contains(&"rgba".to_string()));
        assert!(args.contains(&"pipe:0".to_string()));
        assert!(args.contains(&"-nostats".to_string()));
        assert!(args.contains(&"-vsync".to_string()));
        assert!(args.contains(&"1920x1080".to_string()));
    }

    #[test]
    fn review1_high4_rejects_odd_dimensions_and_honors_hidden_tracks_and_channel_priority() {
        let demo = create_demo_project();
        let odd_opts = PipeExportOptions {
            project_root: "/tmp/demo".into(),
            output_path: "/tmp/odd.mp4".into(),
            width: 161,
            height: 91,
            fps: 30.0,
            crf: 20,
        };
        assert!(matches!(
            validate_pipe_export_options(&odd_opts),
            Err(ExportError::InvalidRequest(_))
        ));
        assert!(matches!(
            export_timeline_with_wgpu_pipe(&demo.manifest, &demo.motion_scenes, &odd_opts, |_| {}),
            Err(ExportError::InvalidRequest(_))
        ));

        let mut manifest = demo.manifest.clone();
        let mut lower = Clip::new("clip-lower", "track-v1", TrackKind::Video, "Lower", 0.0, 4.0);
        lower.motion_scene = Some("motion/scene-2-lower-third.motion.json".into());
        let mut upper = Clip::new("clip-upper", "track-v2", TrackKind::Video, "Upper", 0.0, 4.0);
        upper.motion_scene = Some("motion/scene-1-hook.motion.json".into());
        manifest.clips = vec![lower, upper];

        let (selected, _) = select_active_motion_clip(&manifest, &demo.motion_scenes, 1.0).unwrap();
        assert_eq!(selected.id, "clip-upper", "higher channel V2 must win over V1");

        manifest
            .tracks
            .iter_mut()
            .find(|t| t.id == "track-v2")
            .unwrap()
            .hidden = true;
        let (fallback, _) = select_active_motion_clip(&manifest, &demo.motion_scenes, 1.0).unwrap();
        assert_eq!(fallback.id, "clip-lower", "hidden track must be skipped");
    }

    #[test]
    fn end_to_end_wgpu_pipe_produces_valid_mp4_when_gpu_and_ffmpeg_available() {
        if ffmpeg_binary().is_err() || GpuContext::new_headless().is_err() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let out_mp4 = tmp.path().join("pipe_test.mp4");

        let mut demo = create_demo_project();
        demo.manifest.clips.retain(|c| c.id == "clip-scene-1");
        demo.manifest.clips[0].duration = 0.3;

        let opts = PipeExportOptions {
            project_root: tmp.path().to_string_lossy().into_owned(),
            output_path: out_mp4.to_string_lossy().into_owned(),
            width: 160,
            height: 90,
            fps: 10.0,
            crf: 28,
        };

        let mut finished = false;
        let path = export_timeline_with_wgpu_pipe(&demo.manifest, &demo.motion_scenes, &opts, |p| {
            if p.status == ExportStatus::Completed {
                finished = true;
            }
        })
        .expect("wgpu -> ffmpeg pipe export should succeed");

        assert!(finished);
        assert_eq!(path, out_mp4.to_string_lossy());
        assert!(out_mp4.is_file());
        assert!(std::fs::metadata(&out_mp4).unwrap().len() > 500);
    }

    #[test]
    fn wgpu_pipe_exports_clip_with_visual_modifiers_cleanly() {
        if ffmpeg_binary().is_err() || GpuContext::new_headless().is_err() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let out_mp4 = tmp.path().join("pipe_modifiers_test.mp4");

        let mut demo = create_demo_project();
        demo.manifest.clips.retain(|c| c.id == "clip-scene-1");
        demo.manifest.clips[0].duration = 0.2;
        anakot_core::add_visual_modifier(
            &mut demo.manifest,
            "clip-scene-1",
            anakot_core::VisualModifierEffect::Invert { amount: 1.0 },
        )
        .unwrap();
        anakot_core::add_visual_modifier(
            &mut demo.manifest,
            "clip-scene-1",
            anakot_core::VisualModifierEffect::Vignette {
                intensity: 0.7,
                softness: 0.4,
                roundness: 1.0,
            },
        )
        .unwrap();

        let opts = PipeExportOptions {
            project_root: tmp.path().to_string_lossy().into_owned(),
            output_path: out_mp4.to_string_lossy().into_owned(),
            width: 160,
            height: 90,
            fps: 10.0,
            crf: 28,
        };
        let path = export_timeline_with_wgpu_pipe(&demo.manifest, &demo.motion_scenes, &opts, |_| {})
            .expect("wgpu pipe export with modifiers should succeed");
        assert_eq!(path, out_mp4.to_string_lossy());
        assert!(out_mp4.is_file());
        assert!(std::fs::metadata(&out_mp4).unwrap().len() > 400);
    }

    #[test]
    fn wgpu_pipe_exports_exact_frames_video_text_and_clean_deduped_audio() {
        let Ok(ffmpeg) = ffmpeg_binary() else {
            return;
        };
        let Ok(ffprobe) = anakot_media::probe::ffprobe_binary() else {
            return;
        };
        if GpuContext::new_headless().is_err() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let src_mp4 = tmp.path().join("src_clip.mp4");
        // 1.0s solid green video at 30fps + clean 440Hz mono 44.1kHz tone at amplitude 0.25.
        let status = Command::new(&ffmpeg)
            .args([
                "-v", "error", "-y",
                "-f", "lavfi", "-i", "color=c=green:s=320x180:d=1:r=30",
                "-f", "lavfi", "-i", "sine=f=440:r=44100:d=1",
                "-af", "volume=0.25",
                "-c:v", "libx264", "-pix_fmt", "yuv420p",
                "-c:a", "aac", "-b:a", "128k",
            ])
            .arg(&src_mp4)
            .status()
            .unwrap();
        assert!(status.success());

        // Timeline: 3.0s @ 30fps = exact 90 frames.
        // - [0.5s, 1.5s): Movie clip + linked Audio clip (must NOT double-mix!)
        // - [0.5s, 1.5s): Moved Text layer on V2 ("HELLO", white, centered, moved up)
        // - [2.0s, 3.0s): MotionScene clip (must render non-black frame)
        // - [0.0s, 0.5s) and [1.5s, 3.0s): PURE SILENCE (zero tone/buzz!)
        let mut demo = create_demo_project();
        demo.manifest.width = 320;
        demo.manifest.height = 180;
        demo.manifest.fps = 30.0;
        demo.manifest.tracks = vec![
            Track {
                id: "track-v2".into(),
                kind: TrackKind::Video,
                name: "V2".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 0,
                channel: Some(3),
            },
            Track {
                id: "track-v1".into(),
                kind: TrackKind::Video,
                name: "V1".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 1,
                channel: Some(2),
            },
            Track {
                id: "track-a1".into(),
                kind: TrackKind::Audio,
                name: "A1".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 2,
                channel: Some(1),
            },
        ];

        let mut video_clip = Clip::new("vid-1", "track-v1", TrackKind::Video, "Src", 0.5, 1.0);
        video_clip.strip_type = Some(StripType::Movie);
        video_clip.source_path = Some(src_mp4.to_string_lossy().into_owned());
        video_clip.connected_group_id = Some("grp-1".into());

        let mut audio_clip = Clip::new("aud-1", "track-a1", TrackKind::Audio, "Src Audio", 0.5, 1.0);
        audio_clip.strip_type = Some(StripType::Sound);
        audio_clip.source_path = Some(src_mp4.to_string_lossy().into_owned());
        audio_clip.connected_group_id = Some("grp-1".into());

        let mut text_clip = Clip::new("txt-1", "track-v2", TrackKind::Video, "Title", 0.5, 1.0);
        text_clip.strip_type = Some(StripType::Text);
        text_clip.transform.x = 0.0;
        text_clip.transform.y = 0.0;
        text_clip.text = Some(TextStripData {
            text: "HELLO".into(),
            size: 54.0,
            color: "#ffffff".into(),
            align: CoreTextAlign::Center,
            valign: Some(CoreTextValign::Middle),
            wrap_width: None,
            outline: None,
            shadow: None,
            font_family: Some("Sans-Serif".into()),
            bold: Some(true),
            italic: Some(false),
            box_enabled: Some(false),
            box_color: None,
            box_margin: None,
            ..TextStripData::default()
        });

        let mut motion_clip = Clip::new("mot-1", "track-v1", TrackKind::Video, "Hook", 2.0, 1.0);
        motion_clip.strip_type = Some(StripType::Motion);
        motion_clip.motion_scene = Some("motion/scene-1-hook.motion.json".into());

        demo.manifest.clips = vec![video_clip, audio_clip, text_clip, motion_clip];

        let out_mp4 = tmp.path().join("full_export.mp4");
        let opts = PipeExportOptions {
            project_root: tmp.path().to_string_lossy().into_owned(),
            output_path: out_mp4.to_string_lossy().into_owned(),
            width: 320,
            height: 180,
            fps: 30.0,
            crf: 22,
        };
        export_timeline_with_wgpu_pipe(&demo.manifest, &demo.motion_scenes, &opts, |_| {})
            .expect("full multi-layer pipe export should succeed");

        // 1. Verify exact frame count = 90 (100% of frames rendered!).
        let probe = Command::new(&ffprobe)
            .args([
                "-v", "error", "-count_frames",
                "-select_streams", "v:0",
                "-show_entries", "stream=nb_read_frames",
                "-of", "default=noprint_wrappers=1:nokey=1",
            ])
            .arg(&out_mp4)
            .output()
            .unwrap();
        let frame_count: usize = String::from_utf8_lossy(&probe.stdout).trim().parse().unwrap();
        assert_eq!(frame_count, 90, "export must render all 90 frames (got {frame_count})");

        // 2. Verify frame at t=1.0s has green video background AND bright white text pixels!
        let f1 = Command::new(&ffmpeg)
            .args([
                "-v", "error", "-ss", "1.0", "-i",
            ])
            .arg(&out_mp4)
            .args(["-frames:v", "1", "-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
            .output()
            .unwrap();
        assert_eq!(f1.stdout.len(), 320 * 180 * 4);
        let green_bg_px = f1.stdout.as_chunks::<4>().0.iter().filter(|p| p[1] > 100 && p[0] < 60 && p[2] < 60).count();
        let white_txt_px = f1.stdout.as_chunks::<4>().0.iter().filter(|p| p[0] > 200 && p[1] > 200 && p[2] > 200).count();
        assert!(green_bg_px > 20_000, "expected green video background in exported frame, got {green_bg_px}");
        assert!(white_txt_px > 50, "expected visible white text pixels in exported frame, got {white_txt_px}");

        // 3. Verify audio cleanliness: silence regions near 0, active region clean ~440Hz, no clipping, no double-mix!
        let wav_bytes = Command::new(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&out_mp4)
            .args(["-vn", "-ac", "2", "-ar", "48000", "-f", "s16le", "pipe:1"])
            .output()
            .unwrap()
            .stdout;
        let samples: Vec<i16> = wav_bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|p| i16::from_le_bytes(*p))
            .collect();
        let left: Vec<i16> = samples.iter().step_by(2).copied().collect();
        assert!(left.len() >= 48_000 * 3 - 2048);

        let pre_max = left[..20_000].iter().map(|s| s.unsigned_abs()).max().unwrap();
        let post_max = left[80_000..135_000].iter().map(|s| s.unsigned_abs()).max().unwrap();
        let active = &left[30_000..66_000];
        let active_max = active.iter().map(|s| s.unsigned_abs()).max().unwrap();
        let dc_offset = (active.iter().map(|&s| s as f64).sum::<f64>() / active.len() as f64).abs();
        let clipped = left.iter().filter(|s| s.unsigned_abs() >= 32760).count();
        let zero_crossings = active.windows(2).filter(|w| w[0] <= 0 && w[1] > 0).count();
        let est_hz = zero_crossings as f64 / (active.len() as f64 / 48_000.0);

        assert!(pre_max <= 16, "expected pure silence before clip, got peak {pre_max}");
        assert!(post_max <= 16, "expected pure silence after clip, got peak {post_max}");
        // Single-source 0.25 amplitude (from FFmpeg sine=0.125 default * 0.25) -> ~1024 peak;
        // must be audible and nowhere near clipped or doubled!
        assert!(active_max > 200 && active_max < 20_000, "unexpected active peak {active_max}");
        assert!(clipped == 0, "expected 0 clipped samples, got {clipped}");
        assert!(dc_offset < 50.0, "expected near-zero DC offset, got {dc_offset}");
        assert!(
            (est_hz - 440.0).abs() < 8.0,
            "expected clean 440 Hz tone without weird artifacts, got {est_hz:.1} Hz"
        );
    }

    #[test]
    fn wgpu_pipe_renders_shapes_standalone_composited_channel_ordered_and_below_text() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        use anakot_core::{ShapeKind, ShapeStripData, ShapeStroke};

        let w = 160u32;
        let h = 90u32;
        let target =
            ctx.create_offscreen_target_with_format(w, h, wgpu::TextureFormat::Rgba8Unorm);
        let mut compositor = StageCompositor::new(&ctx, target.format);
        let mut overlay_ui = UiBatchRenderer::new(&ctx, target.format);
        let mut text = TextRenderer::new();
        let mut atlas_ver = 0_u64;
        let mut video_readers = HashMap::new();
        let mut image_cache = HashMap::new();
        let opts = PipeExportOptions {
            project_root: "/tmp".into(),
            output_path: "/tmp/shape_test.mp4".into(),
            width: w,
            height: h,
            fps: 30.0,
            crf: 22,
        };
        let px_at = |rgba: &[u8], x: usize, y: usize| -> [u8; 4] {
            let i = (y * w as usize + x) * 4;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        let make_tracks = || {
            vec![
                Track {
                    id: "track-v4".into(),
                    kind: TrackKind::Video,
                    name: "V4".into(),
                    muted: false,
                    hidden: false,
                    locked: false,
                    order: 0,
                    channel: Some(4),
                },
                Track {
                    id: "track-v3".into(),
                    kind: TrackKind::Video,
                    name: "V3".into(),
                    muted: false,
                    hidden: false,
                    locked: false,
                    order: 1,
                    channel: Some(3),
                },
                Track {
                    id: "track-v2".into(),
                    kind: TrackKind::Video,
                    name: "V2".into(),
                    muted: false,
                    hidden: false,
                    locked: false,
                    order: 2,
                    channel: Some(2),
                },
                Track {
                    id: "track-v1".into(),
                    kind: TrackKind::Video,
                    name: "V1".into(),
                    muted: false,
                    hidden: false,
                    locked: false,
                    order: 3,
                    channel: Some(1),
                },
            ]
        };

        // 1. Standalone shapes-only frame: Rectangle + RoundedRectangle + Ellipse (stroke-only).
        let mut m1 = create_demo_project().manifest;
        m1.name = "Shapes Standalone".into();
        m1.width = w;
        m1.height = h;
        m1.fps = 30.0;
        m1.tracks = make_tracks();

        let mut rect = Clip::new("s-rect", "track-v1", TrackKind::Video, "Rect", 0.0, 4.0);
        rect.strip_type = Some(StripType::Shape);
        rect.transform.x = -50.0;
        rect.shape = Some(ShapeStripData {
            kind: ShapeKind::Rectangle,
            width: 36.0,
            height: 36.0,
            corner_radius: 0.0,
            fill: Some("#f02020".into()),
            stroke: None,
            ..ShapeStripData::default()
        });

        let mut rrect = Clip::new("s-rrect", "track-v2", TrackKind::Video, "RRect", 0.0, 4.0);
        rrect.strip_type = Some(StripType::Shape);
        rrect.shape = Some(ShapeStripData {
            kind: ShapeKind::RoundedRectangle,
            width: 36.0,
            height: 36.0,
            corner_radius: 10.0,
            fill: Some("#20e040".into()),
            stroke: None,
            ..ShapeStripData::default()
        });

        let mut ellipse = Clip::new("s-ell", "track-v3", TrackKind::Video, "Ell", 0.0, 4.0);
        ellipse.strip_type = Some(StripType::Shape);
        ellipse.transform.x = 50.0;
        ellipse.shape = Some(ShapeStripData {
            kind: ShapeKind::Ellipse,
            width: 40.0,
            height: 24.0,
            corner_radius: 0.0,
            fill: None,
            stroke: Some(ShapeStroke::new("#3060ff", 5.0)),
            ..ShapeStripData::default()
        });

        m1.clips = vec![rect, rrect, ellipse];
        let empty_scenes = BTreeMap::new();
        render_export_frame_to_target(
            &ctx,
            &target,
            &mut compositor,
            &mut overlay_ui,
            &mut text,
            &mut atlas_ver,
            &m1,
            &empty_scenes,
            &opts,
            None,
            &mut video_readers,
            &mut image_cache,
            1.0,
        );
        let rgba1 = ctx.readback_rgba8(&target).unwrap();
        // Background outside shapes stays opaque black.
        assert_eq!(px_at(&rgba1, 4, 4), [0, 0, 0, 255]);
        // Left Rectangle center (30, 45) -> red.
        let r_px = px_at(&rgba1, 30, 45);
        assert!(r_px[0] > 200 && r_px[1] < 50 && r_px[3] == 255, "rect={r_px:?}");
        // Center RoundedRectangle (80, 45) -> green.
        let g_px = px_at(&rgba1, 80, 45);
        assert!(g_px[1] > 190 && g_px[0] < 50 && g_px[3] == 255, "rrect={g_px:?}");
        // Right stroke-only Ellipse: interior (130, 45) stays black, top boundary (130, 33) -> blue!
        let ell_in = px_at(&rgba1, 130, 45);
        let ell_edge = px_at(&rgba1, 130, 33);
        assert!(ell_in[2] < 20, "stroke-only ellipse center should be black, got {ell_in:?}");
        assert!(ell_edge[2] > 180 && ell_edge[0] < 80, "stroke-only ellipse edge should be blue, got {ell_edge:?}");

        // 2. Composited over a solid green Color base visual on V2:
        //    - Shape on V1 (below V2) must NOT draw over V2 base visual.
        //    - Shape on V3 (red, 80x60) draws over V2 green base visual (base stays visible outside!).
        //    - Shape on V4 (blue, 40x30) draws over V3 red shape (ascending channel order!).
        let mut m2 = create_demo_project().manifest;
        m2.name = "Shapes Over Base".into();
        m2.width = w;
        m2.height = h;
        m2.fps = 30.0;
        m2.tracks = make_tracks();

        let mut below_shape = Clip::new("s-below", "track-v1", TrackKind::Video, "Below", 0.0, 4.0);
        below_shape.strip_type = Some(StripType::Shape);
        below_shape.shape = Some(ShapeStripData {
            kind: ShapeKind::Rectangle,
            width: 160.0,
            height: 90.0,
            corner_radius: 0.0,
            fill: Some("#ffff00".into()),
            stroke: None,
            ..ShapeStripData::default()
        });

        let mut base_color = Clip::new("base-green", "track-v2", TrackKind::Video, "Base", 0.0, 4.0);
        base_color.strip_type = Some(StripType::Color);
        base_color.color = Some("#10c020".into());

        let mut lower_shape = Clip::new("s-v3-red", "track-v3", TrackKind::Video, "Red", 0.0, 4.0);
        lower_shape.strip_type = Some(StripType::Shape);
        lower_shape.shape = Some(ShapeStripData {
            kind: ShapeKind::Rectangle,
            width: 80.0,
            height: 60.0,
            corner_radius: 0.0,
            fill: Some("#f02020".into()),
            stroke: None,
            ..ShapeStripData::default()
        });

        let mut upper_shape = Clip::new("s-v4-blue", "track-v4", TrackKind::Video, "Blue", 0.0, 4.0);
        upper_shape.strip_type = Some(StripType::Shape);
        upper_shape.shape = Some(ShapeStripData {
            kind: ShapeKind::Rectangle,
            width: 40.0,
            height: 30.0,
            corner_radius: 0.0,
            fill: Some("#2040f0".into()),
            stroke: None,
            ..ShapeStripData::default()
        });

        // Deliberately unsorted clip order in manifest.
        m2.clips = vec![upper_shape, base_color, lower_shape, below_shape];
        render_export_frame_to_target(
            &ctx,
            &target,
            &mut compositor,
            &mut overlay_ui,
            &mut text,
            &mut atlas_ver,
            &m2,
            &empty_scenes,
            &opts,
            None,
            &mut video_readers,
            &mut image_cache,
            1.0,
        );
        let rgba2 = ctx.readback_rgba8(&target).unwrap();

        // Corner (8, 8): green base visual (NOT yellow V1 shape and NOT wiped to black!).
        let corner2 = px_at(&rgba2, 8, 8);
        assert!(corner2[1] > 160 && corner2[0] < 40 && corner2[2] < 50, "corner={corner2:?}");
        // Ring (50, 45): V3 red shape over green base.
        let mid2 = px_at(&rgba2, 50, 45);
        assert!(mid2[0] > 200 && mid2[1] < 50 && mid2[2] < 50, "mid={mid2:?}");
        // Center (80, 45): V4 blue shape over V3 red shape.
        let top2 = px_at(&rgba2, 80, 45);
        assert!(top2[2] > 200 && top2[0] < 50 && top2[1] < 80, "top={top2:?}");

        // 3. Text overlay on V4 draws ON TOP of Shape on V3 (and hidden V4 hides blue shape).
        m2.tracks
            .iter_mut()
            .find(|t| t.id == "track-v4")
            .unwrap()
            .hidden = true;
        let mut txt = Clip::new("txt-top", "track-v3", TrackKind::Video, "Text", 0.0, 4.0);
        txt.strip_type = Some(StripType::Text);
        txt.text = Some(TextStripData {
            text: "MMMM".into(),
            size: 36.0,
            color: "#ffffff".into(),
            align: CoreTextAlign::Center,
            valign: Some(CoreTextValign::Middle),
            wrap_width: None,
            outline: None,
            shadow: None,
            font_family: Some("Sans-Serif".into()),
            bold: Some(true),
            italic: Some(false),
            box_enabled: Some(false),
            box_color: None,
            box_margin: None,
            ..TextStripData::default()
        });
        m2.clips.push(txt);
        render_export_frame_to_target(
            &ctx,
            &target,
            &mut compositor,
            &mut overlay_ui,
            &mut text,
            &mut atlas_ver,
            &m2,
            &empty_scenes,
            &opts,
            None,
            &mut video_readers,
            &mut image_cache,
            1.0,
        );
        let rgba3 = ctx.readback_rgba8(&target).unwrap();
        // Hidden V4 blue shape is gone, V3 red shape fills center region, and white text draws on top!
        let mut white_px_in_center = 0usize;
        for x in 40..120 {
            for y in 20..70 {
                let p = px_at(&rgba3, x, y);
                if p[0] > 210 && p[1] > 210 && p[2] > 210 {
                    white_px_in_center += 1;
                }
            }
        }
        assert!(
            white_px_in_center > 20,
            "expected white text rendered on top of red shape, got {white_px_in_center} white pixels"
        );
    }

    #[test]
    fn wgpu_pipe_vector_runtime_matches_legacy_shape_and_text() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        use anakot_core::{normalize_manifest, ShapeKind, ShapeStripData};

        let w = 320u32;
        let h = 180u32;
        let target =
            ctx.create_offscreen_target_with_format(w, h, wgpu::TextureFormat::Rgba8Unorm);
        let mut compositor = StageCompositor::new(&ctx, target.format);
        let mut overlay_ui = UiBatchRenderer::new(&ctx, target.format);
        let mut text = TextRenderer::new();
        let mut atlas_ver = 0_u64;
        let mut video_readers = HashMap::new();
        let mut image_cache = HashMap::new();
        let empty_scenes = BTreeMap::new();

        let mut demo = create_demo_project();
        demo.manifest.width = w;
        demo.manifest.height = h;
        demo.manifest.clips.clear();
        demo.manifest.tracks = vec![
            Track {
                id: "v2".into(),
                kind: TrackKind::Video,
                name: "V2".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 0,
                channel: Some(2),
            },
            Track {
                id: "v1".into(),
                kind: TrackKind::Video,
                name: "V1".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 1,
                channel: Some(1),
            },
        ];
        let mut shp = Clip::new("s-vec", "v1", TrackKind::Video, "Shape", 0.0, 4.0);
        shp.strip_type = Some(StripType::Shape);
        shp.shape = Some(ShapeStripData {
            kind: ShapeKind::Rect,
            width: 180.0,
            height: 100.0,
            corner_radius: 14.0,
            fill: Some("#3584e4".into()),
            ..ShapeStripData::default()
        });
        let mut txt = Clip::new("t-vec", "v2", TrackKind::Video, "Text", 0.0, 4.0);
        txt.strip_type = Some(StripType::Text);
        txt.text = Some(TextStripData {
            text: "VEC".into(),
            size: 40.0,
            color: "#ffffff".into(),
            align: CoreTextAlign::Center,
            valign: Some(CoreTextValign::Middle),
            box_enabled: Some(false),
            font_family: Some("DejaVu Sans".into()),
            ..TextStripData::default()
        });
        demo.manifest.clips = vec![shp, txt];
        normalize_manifest(&mut demo.manifest);

        let opts = PipeExportOptions {
            project_root: "/tmp".into(),
            output_path: "/tmp/out.mp4".into(),
            width: w,
            height: h,
            fps: 30.0,
            crf: 22,
        };

        render_export_frame_to_target(
            &ctx,
            &target,
            &mut compositor,
            &mut overlay_ui,
            &mut text,
            &mut atlas_ver,
            &demo.manifest,
            &empty_scenes,
            &opts,
            None,
            &mut video_readers,
            &mut image_cache,
            1.0,
        );
        let migrated_rgba = ctx.readback_rgba8(&target).unwrap();

        let mut v3_manifest = demo.manifest.clone();
        anakot_core::prepare_v3_save(&mut v3_manifest);
        render_export_frame_to_target(
            &ctx,
            &target,
            &mut compositor,
            &mut overlay_ui,
            &mut text,
            &mut atlas_ver,
            &v3_manifest,
            &empty_scenes,
            &opts,
            None,
            &mut video_readers,
            &mut image_cache,
            1.0,
        );
        let v3_rgba = ctx.readback_rgba8(&target).unwrap();

        assert_eq!(
            migrated_rgba, v3_rgba,
            "pipe_export migrated v2 vs stripped v3 manifest must render identically"
        );
        let has_shape_blue = v3_rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[2] > 180 && p[0] < 100 && p[3] > 200);
        let has_text_white = v3_rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] > 220 && p[1] > 220 && p[2] > 220 && p[3] > 200);
        assert!(has_shape_blue, "expected rendered blue shape pixels");
        assert!(has_text_white, "expected rendered crisp white text pixels");
    }

    #[test]
    fn vector_effects_background_blur_blurs_lower_track_pixels() {
        let Ok(ctx) = GpuContext::new_headless() else {
            return;
        };
        use anakot_core::{NodeKind, VectorNode, VectorNodeId};
        use anakot_gpu::vector_raster::anakot_vector::{
            Color, Corners, Effect, EffectKind, NodeTransform, Paint,
        };
        use std::sync::Arc;

        let w = 240u32;
        let h = 160u32;
        let target =
            ctx.create_offscreen_target_with_format(w, h, wgpu::TextureFormat::Rgba8Unorm);
        let mut compositor = StageCompositor::new(&ctx, target.format);
        let mut overlay_ui = UiBatchRenderer::new(&ctx, target.format);
        let mut text = TextRenderer::new();
        let mut atlas_ver = 0_u64;
        let mut video_readers = HashMap::new();
        let mut image_cache = HashMap::new();
        let empty_scenes = BTreeMap::new();

        let mut demo = create_demo_project();
        demo.manifest.width = w;
        demo.manifest.height = h;
        demo.manifest.clips.clear();
        demo.manifest.tracks = vec![
            Track {
                id: "v2".into(),
                kind: TrackKind::Video,
                name: "V2".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 0,
                channel: Some(2),
            },
            Track {
                id: "v1".into(),
                kind: TrackKind::Video,
                name: "V1".into(),
                muted: false,
                hidden: false,
                locked: false,
                order: 1,
                channel: Some(1),
            },
        ];

        // Lower track V1: sharp vertical split image (left = pure red, right = pure blue).
        let mut bg_rgba = vec![0u8; (w as usize) * (h as usize) * 4];
        for y in 0..h {
            for x in 0..w {
                let i = ((y * w + x) * 4) as usize;
                if x < w / 2 {
                    bg_rgba[i..i + 4].copy_from_slice(&[255, 0, 0, 255]);
                } else {
                    bg_rgba[i..i + 4].copy_from_slice(&[0, 0, 255, 255]);
                }
            }
        }
        let img_tmp = tempfile::NamedTempFile::new().expect("create temp split bg marker");
        let img_path = img_tmp.path().to_path_buf();
        image_cache.insert(
            img_path.clone(),
            Some(DecodedVideoFrame {
                width: w,
                height: h,
                pts_sec: 0.0,
                rgba: Arc::new(bg_rgba),
            }),
        );

        let mut bg_clip = Clip::new("bg-split", "v1", TrackKind::Video, "BG", 0.0, 4.0);
        bg_clip.strip_type = Some(StripType::Image);
        bg_clip.source_path = Some(img_path.to_string_lossy().into_owned());

        // Upper track V2: translucent frosted BackgroundBlur card straddling x = w/2.
        let card_id = demo.manifest.scene.insert_root(VectorNode {
            transform: NodeTransform {
                x: 70.0,
                y: 40.0,
                width: 100.0,
                height: 80.0,
                ..NodeTransform::default()
            },
            fills: vec![Paint::solid(Color::from_rgba_f32(1.0, 1.0, 1.0, 0.08))],
            effects: vec![Effect::new(
                "bg-blur",
                EffectKind::BackgroundBlur {
                    radius: 22.0,
                    progressive: None,
                },
            )],
            needs_stage_underlay: true,
            ..VectorNode::new(
                VectorNodeId(0),
                "GlassOverlay",
                NodeKind::Rect {
                    corners: Corners::default(),
                },
            )
        });
        let mut glass_clip = Clip::new("glass-v2", "v2", TrackKind::Video, "Glass", 0.0, 4.0);
        glass_clip.strip_type = Some(StripType::Shape);
        glass_clip.vector = Some(card_id);
        demo.manifest.clips = vec![bg_clip, glass_clip];

        let opts = PipeExportOptions {
            project_root: "/tmp".into(),
            output_path: "/tmp/out.mp4".into(),
            width: w,
            height: h,
            fps: 30.0,
            crf: 22,
        };

        render_export_frame_to_target(
            &ctx,
            &target,
            &mut compositor,
            &mut overlay_ui,
            &mut text,
            &mut atlas_ver,
            &demo.manifest,
            &empty_scenes,
            &opts,
            None,
            &mut video_readers,
            &mut image_cache,
            1.0,
        );
        let rgba = ctx.readback_rgba8(&target).unwrap();
        let _ = std::fs::remove_file(&img_path);

        // Outside the card (y=10, x=w/2-2) stays sharp red; inside the card (y=80, x=w/2-1) blurs red+blue!
        let px = |x: u32, y: u32| -> [u8; 4] {
            let i = ((y * w + x) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        let outside = px(w / 2 - 2, 10);
        let inside = px(w / 2 - 1, h / 2);
        assert!(
            outside[0] > 230 && outside[2] < 20,
            "outside card should remain sharp red, got {outside:?}"
        );
        assert!(
            inside[0] > 70 && inside[2] > 70,
            "BackgroundBlur card over lower V1 track should blur red+blue together, got {inside:?}"
        );
    }
}
