//! Reference-video storyboard extraction (Task 3).
//!
//! Extracts 8 evenly spaced JPEG frames from a reference video into
//! `<project>/.ai-editor/reference_frames/` for AI Chat context.

use crate::media::probe::probe_media;
use crate::media::waveform::ffmpeg_binary;
use crate::media::MediaError;
use crate::models::project::ReferenceVideoInfo;
use std::fs;
use std::path::Path;
use std::process::Command;

/// Number of storyboard frames extracted from a reference video.
pub const REFERENCE_FRAME_COUNT: usize = 8;
/// Folder (relative to the project root) that holds extracted storyboard frames.
pub const REFERENCE_FRAMES_DIR: &str = ".ai-editor/reference_frames";

/// Build a short unique id for a reference video.
pub fn new_reference_id() -> String {
    let raw = uuid::Uuid::new_v4().simple().to_string();
    format!("ref_{}", &raw[..8])
}

/// Frame timestamp for storyboard frame `index` (0-based) within a video of
/// `duration` seconds. Samples the midpoint of each equally sized slice so the
/// first and last frames are always safely inside the clip.
pub fn storyboard_timestamp(duration: f64, index: usize, frame_count: usize) -> f64 {
    if duration <= 0.0 || frame_count == 0 {
        return 0.0;
    }
    let slice = duration / frame_count as f64;
    let t = duration * (index as f64 + 0.5) / frame_count as f64;
    t.clamp(0.0, (duration - slice * 0.05).max(0.0))
}

/// Extract an 8-frame storyboard from `video_path` into the project's
/// `.ai-editor/reference_frames/` folder and return the reference info whose
/// `frame_paths` are relative to `project_root`.
pub fn extract_reference_storyboard(
    project_root: impl AsRef<Path>,
    video_path: impl AsRef<Path>,
) -> Result<ReferenceVideoInfo, MediaError> {
    let project_root = project_root.as_ref();
    let video_path = video_path.as_ref();

    if !video_path.is_file() {
        return Err(MediaError::InvalidInput(format!(
            "reference video not found: {}",
            video_path.display()
        )));
    }

    let info = probe_media(video_path)?;
    if !info.has_video {
        return Err(MediaError::InvalidInput(format!(
            "file has no video stream: {}",
            video_path.display()
        )));
    }

    let width = info.width.unwrap_or(0);
    let height = info.height.unwrap_or(0);
    let fps = info.fps.unwrap_or(30.0);
    let duration = if info.duration > 0.0 {
        info.duration
    } else {
        1.0
    };

    let frames_dir = project_root.join(REFERENCE_FRAMES_DIR);
    fs::create_dir_all(&frames_dir)?;

    let id = new_reference_id();
    let ffmpeg = ffmpeg_binary()?;
    let mut frame_paths = Vec::with_capacity(REFERENCE_FRAME_COUNT);

    for index in 0..REFERENCE_FRAME_COUNT {
        let timestamp = storyboard_timestamp(duration, index, REFERENCE_FRAME_COUNT);
        let file_name = format!("{id}_{:02}.jpg", index + 1);
        let output_path = frames_dir.join(&file_name);
        let relative_path = format!("{REFERENCE_FRAMES_DIR}/{file_name}");

        let output = Command::new(&ffmpeg)
            .args(["-v", "error", "-ss", &format!("{timestamp:.3}"), "-i"])
            .arg(video_path)
            .args(["-frames:v", "1", "-q:v", "3", "-y"])
            .arg(&output_path)
            .output()
            .map_err(MediaError::Io)?;

        if !output.status.success() {
            return Err(MediaError::Ffmpeg(format!(
                "failed to extract reference frame {index} at {timestamp:.3}s: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            )));
        }

        if !output_path.is_file() {
            return Err(MediaError::Ffmpeg(format!(
                "ffmpeg did not write reference frame {}",
                output_path.display()
            )));
        }

        frame_paths.push(relative_path);
    }

    let file_name = video_path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "reference.mp4".to_string());

    Ok(ReferenceVideoInfo {
        id,
        source_path: video_path.to_string_lossy().into_owned(),
        file_name,
        duration,
        width,
        height,
        fps,
        frame_paths,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storyboard_timestamps_are_evenly_spaced_midpoints() {
        let times: Vec<f64> = (0..8)
            .map(|index| storyboard_timestamp(8.0, index, 8))
            .collect();
        assert_eq!(times[0], 0.5);
        assert_eq!(times[1], 1.5);
        assert_eq!(times[7], 7.5);

        let last = storyboard_timestamp(1.0, 7, 8);
        assert!(last > 0.9 && last < 1.0, "last={last}");
        assert_eq!(storyboard_timestamp(0.0, 0, 8), 0.0);
    }
}
