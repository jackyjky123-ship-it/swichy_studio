//! FFprobe-based media inspection and FPS parsing helpers (Task 3).

use crate::media::MediaError;
use serde_json::Value;
use std::path::Path;
use std::process::Command;

/// A normalized summary of the streams discovered by FFprobe.
#[derive(Debug, Clone, PartialEq)]
pub struct ProbeInfo {
    pub duration: f64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub has_video: bool,
    pub has_audio: bool,
}

impl Default for ProbeInfo {
    fn default() -> Self {
        Self {
            duration: 0.0,
            width: None,
            height: None,
            fps: None,
            video_codec: None,
            audio_codec: None,
            has_video: false,
            has_audio: false,
        }
    }
}

/// Parse an FFmpeg rational or decimal frame rate such as `"30000/1001"`,
/// `"24000/1001"`, `"30"` or `"29.97"`.
///
/// Returns `None` for invalid, zero, negative, or non-finite values.
pub fn parse_fps(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let fps = if let Some((num, den)) = trimmed.split_once('/') {
        let num: f64 = num.trim().parse().ok()?;
        let den: f64 = den.trim().parse().ok()?;
        if !num.is_finite() || !den.is_finite() || den == 0.0 {
            return None;
        }
        num / den
    } else {
        trimmed.parse::<f64>().ok()?
    };

    if fps.is_finite() && fps > 0.0 {
        Some(fps)
    } else {
        None
    }
}

fn json_number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
}

/// Locate the `ffprobe` binary on `PATH`.
pub fn ffprobe_binary() -> Result<std::path::PathBuf, MediaError> {
    which::which("ffprobe").map_err(|_| MediaError::ToolMissing("ffprobe"))
}

/// Probe a media file with `ffprobe -print_format json -show_format -show_streams`.
pub fn probe_media(path: impl AsRef<Path>) -> Result<ProbeInfo, MediaError> {
    let path = path.as_ref();
    let binary = ffprobe_binary()?;

    let output = Command::new(binary)
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path)
        .output()
        .map_err(MediaError::Io)?;

    if !output.status.success() {
        return Err(MediaError::Probe(format!(
            "ffprobe failed for {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }

    let json: Value = serde_json::from_slice(&output.stdout)?;
    let mut info = ProbeInfo::default();

    if let Some(streams) = json.get("streams").and_then(Value::as_array) {
        let mut max_stream_duration = 0.0_f64;

        for stream in streams {
            if let Some(dur) = stream.get("duration").and_then(json_number) {
                if dur.is_finite() && dur > max_stream_duration {
                    max_stream_duration = dur;
                }
            }

            match stream.get("codec_type").and_then(Value::as_str) {
                Some("video") if !info.has_video => {
                    info.has_video = true;
                    info.video_codec = stream
                        .get("codec_name")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    info.width = stream
                        .get("width")
                        .and_then(Value::as_u64)
                        .and_then(|v| u32::try_from(v).ok());
                    info.height = stream
                        .get("height")
                        .and_then(Value::as_u64)
                        .and_then(|v| u32::try_from(v).ok());
                    info.fps = stream
                        .get("avg_frame_rate")
                        .and_then(Value::as_str)
                        .and_then(parse_fps)
                        .or_else(|| {
                            stream
                                .get("r_frame_rate")
                                .and_then(Value::as_str)
                                .and_then(parse_fps)
                        });
                }
                Some("audio") if !info.has_audio => {
                    info.has_audio = true;
                    info.audio_codec = stream
                        .get("codec_name")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
                _ => {}
            }
        }

        let format_duration = json
            .get("format")
            .and_then(|format| format.get("duration"))
            .and_then(json_number)
            .unwrap_or(0.0);
        info.duration = if format_duration.is_finite()
            && format_duration > 0.0
            && format_duration >= max_stream_duration
        {
            format_duration
        } else {
            max_stream_duration
        };
    } else if let Some(format_duration) = json
        .get("format")
        .and_then(|format| format.get("duration"))
        .and_then(json_number)
    {
        info.duration = format_duration;
    }

    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_fps_handles_fractional_rates() {
        let ntsc = parse_fps("30000/1001").expect("valid NTSC 30 fps");
        assert!((ntsc - 29.970_029_970).abs() < 1e-6, "got {ntsc}");

        let film = parse_fps("24000/1001").expect("valid NTSC 24 fps");
        assert!((film - 23.976_023_976).abs() < 1e-6, "got {film}");

        let sixty = parse_fps("60000/1001").expect("valid NTSC 60 fps");
        assert!((sixty - 59.940_059_940).abs() < 1e-6, "got {sixty}");
    }

    #[test]
    fn parse_fps_handles_integer_and_decimal_rates() {
        assert_eq!(parse_fps("30"), Some(30.0));
        assert_eq!(parse_fps(" 24 "), Some(24.0));
        assert_eq!(parse_fps("29.97"), Some(29.97));
        assert_eq!(parse_fps("30/1"), Some(30.0));
    }

    #[test]
    fn parse_fps_rejects_invalid_values() {
        assert_eq!(parse_fps(""), None);
        assert_eq!(parse_fps("0/0"), None);
        assert_eq!(parse_fps("30000/0"), None);
        assert_eq!(parse_fps("30/0"), None);
        assert_eq!(parse_fps("-30"), None);
        assert_eq!(parse_fps("abc"), None);
        assert_eq!(parse_fps("30/abc"), None);
        assert_eq!(parse_fps("NaN"), None);
        assert_eq!(parse_fps("inf"), None);
    }
}
