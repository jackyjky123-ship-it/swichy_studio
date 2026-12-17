//! RIFF/WAVE parsing, stitching, canonical PCM16 encoding and waveform peaks.
//!
//! Gemini TTS responses are 24kHz mono 16-bit PCM (either raw or wrapped in a
//! RIFF container). Multi-chunk scripts produce multiple WAV payloads that are
//! concatenated sample-by-sample and re-encoded with a canonical 44-byte header.

/// Sample rate produced by Gemini 3.8 TTS.
pub const TTS_SAMPLE_RATE: u32 = 24_000;
/// Channel count produced by Gemini 3.8 TTS.
pub const TTS_CHANNELS: u16 = 1;
/// Bit depth produced by Gemini 3.8 TTS.
pub const TTS_BITS_PER_SAMPLE: u16 = 16;
/// Number of waveform peak buckets returned to the frontend.
pub const WAVEFORM_BUCKETS: usize = 200;

/// Decoded PCM16 WAV payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcmWav {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits_per_sample: u16,
    pub samples: Vec<i16>,
}

impl PcmWav {
    /// Duration in seconds of this payload.
    pub fn duration_sec(&self) -> f64 {
        if self.sample_rate == 0 || self.channels == 0 {
            return 0.0;
        }
        self.samples.len() as f64 / (self.sample_rate as f64 * self.channels as f64)
    }
}

/// True when `bytes` begin with a RIFF/WAVE container.
pub fn is_riff_wav(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE"
}

fn read_u16_le(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_u32_le(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// Parse and validate a 24kHz mono 16-bit PCM RIFF/WAVE buffer.
pub fn parse_wav(bytes: &[u8]) -> Result<PcmWav, String> {
    if bytes.len() < 12 {
        return Err("invalid WAV: buffer is shorter than a RIFF header".to_string());
    }
    if &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("invalid WAV: missing RIFF/WAVE signature".to_string());
    }

    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut data: Vec<u8> = Vec::new();
    let mut found_data = false;

    let mut offset = 12usize;
    while offset + 8 <= bytes.len() {
        let chunk_id = &bytes[offset..offset + 4];
        let chunk_size = read_u32_le(bytes, offset + 4) as usize;
        let body_start = offset + 8;
        let body_end = body_start
            .checked_add(chunk_size)
            .ok_or_else(|| "invalid WAV: chunk size overflow".to_string())?;
        if body_end > bytes.len() {
            return Err(format!(
                "invalid WAV: truncated chunk {:?}",
                String::from_utf8_lossy(chunk_id)
            ));
        }

        if chunk_id == b"fmt " {
            if chunk_size < 16 {
                return Err("invalid WAV: fmt chunk is too short".to_string());
            }
            let audio_format = read_u16_le(bytes, body_start);
            let channels = read_u16_le(bytes, body_start + 2);
            let sample_rate = read_u32_le(bytes, body_start + 4);
            let bits_per_sample = read_u16_le(bytes, body_start + 14);
            fmt = Some((audio_format, channels, sample_rate, bits_per_sample));
        } else if chunk_id == b"data" {
            data.extend_from_slice(&bytes[body_start..body_end]);
            found_data = true;
        }

        // RIFF chunks are word-aligned with a trailing pad byte when odd-sized.
        let padded_end = body_end + (chunk_size & 1);
        offset = padded_end.min(bytes.len());
    }

    let (audio_format, channels, sample_rate, bits_per_sample) =
        fmt.ok_or_else(|| "invalid WAV: missing fmt chunk".to_string())?;
    if !found_data {
        return Err("invalid WAV: missing data chunk".to_string());
    }
    if audio_format != 1 {
        return Err(format!(
            "unsupported WAV format: expected PCM (1), got {audio_format}"
        ));
    }
    if channels != TTS_CHANNELS
        || sample_rate != TTS_SAMPLE_RATE
        || bits_per_sample != TTS_BITS_PER_SAMPLE
    {
        return Err(format!(
            "unsupported WAV format: expected {}Hz mono 16-bit PCM, got {}Hz {}ch {}-bit",
            TTS_SAMPLE_RATE, sample_rate, channels, bits_per_sample
        ));
    }
    if !data.len().is_multiple_of(2) {
        return Err("invalid WAV: PCM16 data length is not aligned to 2 bytes".to_string());
    }

    let samples: Vec<i16> = data
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_le_bytes(*pair))
        .collect();

    Ok(PcmWav {
        sample_rate,
        channels,
        bits_per_sample,
        samples,
    })
}

/// Encode little-endian PCM16 samples as a canonical 44-byte-header WAV.
pub fn encode_wav(samples: &[i16], sample_rate: u32, channels: u16) -> Vec<u8> {
    let data_size = (samples.len() * 2) as u32;
    let byte_rate = sample_rate * channels as u32 * (TTS_BITS_PER_SAMPLE as u32 / 8);
    let block_align = channels * (TTS_BITS_PER_SAMPLE / 8);

    let mut out = Vec::with_capacity(44 + samples.len() * 2);
    out.extend_from_slice(b"RIFF");
    push_u32(&mut out, 36 + data_size);
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    push_u32(&mut out, 16);
    push_u16(&mut out, 1);
    push_u16(&mut out, channels);
    push_u32(&mut out, sample_rate);
    push_u32(&mut out, byte_rate);
    push_u16(&mut out, block_align);
    push_u16(&mut out, TTS_BITS_PER_SAMPLE);
    out.extend_from_slice(b"data");
    push_u32(&mut out, data_size);
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}

/// Convert raw 24kHz mono PCM16 bytes into a canonical WAV container.
///
/// If `pcm_bytes` is already a RIFF/WAVE container it is returned unchanged.
pub fn normalize_pcm_or_wav(pcm_bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    if is_riff_wav(&pcm_bytes) {
        // Validate eagerly so callers fail with a useful message.
        parse_wav(&pcm_bytes)?;
        return Ok(pcm_bytes);
    }
    if !pcm_bytes.len().is_multiple_of(2) {
        return Err("invalid raw PCM16 audio: byte length must be even".to_string());
    }
    let samples: Vec<i16> = pcm_bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| i16::from_le_bytes(*pair))
        .collect();
    Ok(encode_wav(&samples, TTS_SAMPLE_RATE, TTS_CHANNELS))
}

/// Stitch multiple 24kHz mono 16-bit WAV chunks into one canonical WAV.
pub fn stitch_wav_chunks(chunks: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    if chunks.is_empty() {
        return Err("cannot stitch WAV: no audio chunks provided".to_string());
    }

    let mut total_samples = 0usize;
    let mut parsed = Vec::with_capacity(chunks.len());
    for (index, chunk) in chunks.iter().enumerate() {
        let wav = parse_wav(chunk)
            .map_err(|err| format!("invalid WAV chunk {}: {err}", index + 1))?;
        total_samples += wav.samples.len();
        parsed.push(wav);
    }

    let mut samples = Vec::with_capacity(total_samples);
    for wav in parsed {
        samples.extend_from_slice(&wav.samples);
    }

    Ok(encode_wav(&samples, TTS_SAMPLE_RATE, TTS_CHANNELS))
}

/// Extract a 200-bucket normalized (`0.0..=1.0`) peak waveform from PCM samples.
pub fn extract_peaks_from_samples(samples: &[i16]) -> Vec<f32> {
    let mut peaks = vec![0.0f32; WAVEFORM_BUCKETS];
    if samples.is_empty() {
        return peaks;
    }

    let n = samples.len();
    for (bucket, peak) in peaks.iter_mut().enumerate() {
        let start = bucket * n / WAVEFORM_BUCKETS;
        let mut end = (bucket + 1) * n / WAVEFORM_BUCKETS;
        if end <= start {
            end = (start + 1).min(n);
        }
        let mut max_abs = 0i32;
        for &sample in &samples[start..end] {
            let magnitude = (sample as i32).abs();
            if magnitude > max_abs {
                max_abs = magnitude;
            }
        }
        *peak = (max_abs as f32 / 32767.0).clamp(0.0, 1.0);
    }
    peaks
}

/// Parse a WAV buffer and return exactly 200 normalized waveform peaks.
pub fn extract_wav_peaks(wav_bytes: &[u8]) -> Result<Vec<f32>, String> {
    let wav = parse_wav(wav_bytes)?;
    Ok(extract_peaks_from_samples(&wav.samples))
}

/// Duration in seconds of a canonical 24kHz mono 16-bit WAV buffer.
pub fn wav_duration_sec(wav_bytes: &[u8]) -> Result<f64, String> {
    Ok(parse_wav(wav_bytes)?.duration_sec())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav_from_samples(samples: &[i16]) -> Vec<u8> {
        encode_wav(samples, TTS_SAMPLE_RATE, TTS_CHANNELS)
    }

    #[test]
    fn parse_and_encode_round_trip() {
        let samples = vec![0, 100, -100, 32767, -32768, 1234];
        let bytes = wav_from_samples(&samples);
        assert_eq!(bytes.len(), 44 + samples.len() * 2);
        assert!(is_riff_wav(&bytes));

        let parsed = parse_wav(&bytes).unwrap();
        assert_eq!(parsed.sample_rate, 24_000);
        assert_eq!(parsed.channels, 1);
        assert_eq!(parsed.bits_per_sample, 16);
        assert_eq!(parsed.samples, samples);
        assert!((parsed.duration_sec() - samples.len() as f64 / 24_000.0).abs() < 1e-12);
    }

    #[test]
    fn parse_rejects_bad_signatures_and_formats() {
        assert!(parse_wav(b"not a wav").is_err());
        assert!(parse_wav(b"RIFF\x00\x00\x00\x00NOPE").is_err());

        // 44.1kHz stereo should be rejected gracefully.
        let bad = encode_wav(&[1, 2, 3, 4], 44_100, 2);
        let err = parse_wav(&bad).unwrap_err();
        assert!(err.contains("unsupported WAV format"));

        // Truncated data chunk.
        let good = wav_from_samples(&[1, 2, 3]);
        assert!(parse_wav(&good[..good.len() - 2]).is_err());
    }

    #[test]
    fn stitch_multi_chunk_produces_valid_wav_with_exact_duration() {
        let chunk_a = wav_from_samples(&vec![1000i16; 24_000]); // 1s
        let chunk_b = wav_from_samples(&vec![-2000i16; 12_000]); // 0.5s
        let stitched = stitch_wav_chunks(&[chunk_a, chunk_b]).unwrap();

        let parsed = parse_wav(&stitched).unwrap();
        assert_eq!(parsed.samples.len(), 36_000);
        assert_eq!(parsed.samples[0], 1000);
        assert_eq!(parsed.samples[23_999], 1000);
        assert_eq!(parsed.samples[24_000], -2000);
        assert_eq!(parsed.samples[35_999], -2000);
        assert!((parsed.duration_sec() - 1.5).abs() < 1e-12);
        assert!((wav_duration_sec(&stitched).unwrap() - 1.5).abs() < 1e-12);

        // Canonical 44-byte header.
        let data_len = 36_000 * 2;
        assert_eq!(&stitched[0..4], b"RIFF");
        assert_eq!(read_u32_le(&stitched, 4) as usize, 36 + data_len);
        assert_eq!(read_u32_le(&stitched, 40) as usize, data_len);
    }

    #[test]
    fn stitch_rejects_empty_and_invalid_chunks() {
        assert!(stitch_wav_chunks(&[]).is_err());
        let good = wav_from_samples(&[1, 2]);
        let err = stitch_wav_chunks(&[good, vec![1, 2, 3]]).unwrap_err();
        assert!(err.contains("chunk 2"));
    }

    #[test]
    fn peaks_have_exactly_200_buckets_with_silence_zero_and_full_scale_one() {
        let silence = wav_from_samples(&vec![0i16; 4_800]);
        let peaks = extract_wav_peaks(&silence).unwrap();
        assert_eq!(peaks.len(), WAVEFORM_BUCKETS);
        assert!(peaks.iter().all(|p| *p == 0.0));

        let full = wav_from_samples(&vec![i16::MAX; 4_800]);
        let peaks = extract_wav_peaks(&full).unwrap();
        assert_eq!(peaks.len(), WAVEFORM_BUCKETS);
        assert!(peaks.iter().all(|p| (*p - 1.0).abs() < 1e-6));

        let min_full = wav_from_samples(&vec![i16::MIN; 4_800]);
        let peaks = extract_wav_peaks(&min_full).unwrap();
        assert!(peaks.iter().all(|p| (*p - 1.0).abs() < 1e-6));
    }

    #[test]
    fn peaks_reflect_amplitude_steps_across_buckets() {
        // One second of silence then one second of half-scale signal.
        let mut samples = vec![0i16; 24_000];
        samples.extend(vec![16_384i16; 24_000]);
        let peaks = extract_peaks_from_samples(&samples);
        assert_eq!(peaks.len(), 200);
        assert_eq!(peaks[0], 0.0);
        assert_eq!(peaks[99], 0.0);
        assert!((peaks[100] - 0.5).abs() < 1e-3);
        assert!((peaks[199] - 0.5).abs() < 1e-3);
    }

    #[test]
    fn peaks_for_empty_and_short_buffers_are_safe() {
        let empty = extract_peaks_from_samples(&[]);
        assert_eq!(empty.len(), 200);
        assert!(empty.iter().all(|p| *p == 0.0));

        let short = extract_peaks_from_samples(&[i16::MAX]);
        assert_eq!(short.len(), 200);
        assert!(short.iter().all(|p| (*p - 1.0).abs() < 1e-6));
    }

    #[test]
    fn normalize_wraps_raw_pcm_and_preserves_valid_wav() {
        let raw = vec![0x00, 0x10, 0x00, 0xF0]; // 4096, -4096
        let wav = normalize_pcm_or_wav(raw).unwrap();
        assert!(is_riff_wav(&wav));
        let parsed = parse_wav(&wav).unwrap();
        assert_eq!(parsed.samples, vec![4096, -4096]);

        let again = normalize_pcm_or_wav(wav.clone()).unwrap();
        assert_eq!(again, wav);
        assert!(normalize_pcm_or_wav(vec![1, 2, 3]).is_err());
    }
}
