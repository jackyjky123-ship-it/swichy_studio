//! PCM waveform peak extraction (Task 3).

use crate::media::MediaError;
use std::path::Path;
use std::process::Command;

/// Default number of waveform buckets used by the editor UI.
pub const WAVEFORM_BUCKETS: usize = 200;
/// Sample rate (mono) used when decoding audio to raw PCM for waveform peaks.
pub const WAVEFORM_SAMPLE_RATE: u32 = 8_000;

/// Reduce mono PCM `i16` samples into `bucket_count` normalized peak values in
/// `0.0..=1.0`.
///
/// Each sample is assigned to a bucket with `floor(index * bucket_count / len)`
/// so samples are distributed evenly across buckets regardless of sample count.
/// Empty inputs (or zero buckets) gracefully yield zeros/empty respectively.
pub fn compute_peaks_from_pcm_i16(samples: &[i16], bucket_count: usize) -> Vec<f32> {
    if bucket_count == 0 {
        return Vec::new();
    }
    if samples.is_empty() {
        return vec![0.0; bucket_count];
    }

    let mut peaks = vec![0.0_f32; bucket_count];
    let len = samples.len() as u128;
    let buckets = bucket_count as u128;

    for (idx, sample) in samples.iter().enumerate() {
        let bucket = ((idx as u128 * buckets) / len) as usize;
        let bucket = bucket.min(bucket_count - 1);
        let amplitude = f32::from(*sample) / f32::from(i16::MAX);
        let magnitude = amplitude.abs().min(1.0);
        if magnitude > peaks[bucket] {
            peaks[bucket] = magnitude;
        }
    }

    peaks
}

/// Locate the `ffmpeg` binary on `PATH`.
pub fn ffmpeg_binary() -> Result<std::path::PathBuf, MediaError> {
    which::which("ffmpeg").map_err(|_| MediaError::ToolMissing("ffmpeg"))
}

/// Decode the audio stream of `path` to mono `s16le` PCM with FFmpeg and reduce
/// it to `bucket_count` normalized waveform peaks.
pub fn extract_waveform_peaks(
    path: impl AsRef<Path>,
    bucket_count: usize,
) -> Result<Vec<f32>, MediaError> {
    let path = path.as_ref();
    let binary = ffmpeg_binary()?;

    let output = Command::new(binary)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-vn",
            "-ac",
            "1",
            "-ar",
            &WAVEFORM_SAMPLE_RATE.to_string(),
            "-f",
            "s16le",
            "-",
        ])
        .output()
        .map_err(MediaError::Io)?;

    if !output.status.success() {
        return Err(MediaError::Ffmpeg(format!(
            "waveform decode failed for {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }

    let samples: Vec<i16> = output
        .stdout
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_le_bytes(*pair))
        .collect();

    Ok(compute_peaks_from_pcm_i16(&samples, bucket_count))
}

/// Convenience wrapper using the canonical 200-bucket resolution.
pub fn extract_waveform_peaks_default(path: impl AsRef<Path>) -> Result<Vec<f32>, MediaError> {
    extract_waveform_peaks(path, WAVEFORM_BUCKETS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn produces_exactly_requested_bucket_count() {
        let samples: Vec<i16> = (0..1_000)
            .map(|i| ((i % 200) as i16) * 100)
            .collect();
        assert_eq!(compute_peaks_from_pcm_i16(&samples, 200).len(), 200);
        assert_eq!(compute_peaks_from_pcm_i16(&samples, 17).len(), 17);
        assert!(compute_peaks_from_pcm_i16(&samples, 0).is_empty());
    }

    #[test]
    fn silence_is_zero_and_full_scale_is_one() {
        let silence = vec![0_i16; 4_000];
        let peaks = compute_peaks_from_pcm_i16(&silence, 200);
        assert_eq!(peaks.len(), 200);
        assert!(peaks.iter().all(|peak| *peak == 0.0));

        let full_scale = vec![i16::MAX; 4_000];
        let peaks = compute_peaks_from_pcm_i16(&full_scale, 200);
        assert_eq!(peaks.len(), 200);
        assert!(peaks.iter().all(|peak| (*peak - 1.0).abs() < f32::EPSILON));

        let negative_full_scale = vec![i16::MIN; 200];
        let peaks = compute_peaks_from_pcm_i16(&negative_full_scale, 200);
        assert!(peaks.iter().all(|peak| (*peak - 1.0).abs() < f32::EPSILON));
    }

    #[test]
    fn bucket_boundaries_group_contiguous_samples() {
        // 8 samples into 4 buckets => [0,1], [2,3], [4,5], [6,7]
        let samples = [0_i16, 16_384, 0, 0, i16::MAX, 0, -16_384, 0];
        let peaks = compute_peaks_from_pcm_i16(&samples, 4);
        assert_eq!(peaks.len(), 4);
        assert!(peaks[0] > 0.49 && peaks[0] < 0.51, "peak0={}", peaks[0]);
        assert_eq!(peaks[1], 0.0);
        assert!((peaks[2] - 1.0).abs() < f32::EPSILON);
        assert!(peaks[3] > 0.49 && peaks[3] < 0.51, "peak3={}", peaks[3]);
    }

    #[test]
    fn empty_samples_yield_zero_buckets() {
        let peaks = compute_peaks_from_pcm_i16(&[], 200);
        assert_eq!(peaks.len(), 200);
        assert!(peaks.iter().all(|peak| *peak == 0.0));
    }

    #[test]
    fn fewer_samples_than_buckets_still_captures_peak() {
        let peaks = compute_peaks_from_pcm_i16(&[i16::MAX, 0, 0], 200);
        assert_eq!(peaks.len(), 200);
        assert_eq!(peaks[0], 1.0);
        assert!(peaks.iter().skip(1).all(|peak| *peak == 0.0));
    }
}
