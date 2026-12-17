//! Gemini 3.8 TTS free-tier speech synthesis module (Task 5).
//!
//! Tauri commands:
//! - `tts_synthesize` — synthesize a script to a cached 24kHz mono WAV
//! - `tts_get_quota` — read today's request/cache-hit quota status
//! - `tts_save_api_key` — persist the Gemini API key (`0600` secrets file)
//! - `tts_get_api_key_status` — report the masked configured key status
//!
//! The synthesis pipeline caches by SHA-256 of `(model, voice, stylePrompt, text)`
//! under `<projectRoot>/.cache/tts/`, chunks scripts > 1200 chars on sentence
//! boundaries, calls the Gemini Interactions REST API per chunk, stitches the
//! resulting 24kHz WAVs, and returns 200 normalized waveform peaks.

pub mod chunker;
pub mod gemini_client;
pub mod quota_cache;
pub mod wav_stitcher;

use crate::models::tts::{
    TtsApiKeyStatus, TtsModelId, TtsQuotaStatus, TtsSynthesizeRequest, TtsSynthesizeResponse,
    TtsVoiceName,
};
use chunker::chunk_script;
use gemini_client::{
    build_http_client, model_wire_id, resolve_api_key, voice_wire_name, GeminiError,
};
use quota_cache::{CacheMetadata, CachedAudio};
use std::path::{Path, PathBuf};
use wav_stitcher::{extract_wav_peaks, stitch_wav_chunks, wav_duration_sec};

/// Resolve `project_root` to an absolute path (without requiring it to exist).
pub fn resolve_project_root(project_root: &str) -> Result<PathBuf, String> {
    let trimmed = project_root.trim();
    if trimmed.is_empty() {
        return Err("projectRoot cannot be empty".to_string());
    }
    let path = PathBuf::from(trimmed);
    let absolute = if path.is_absolute() {
        path
    } else {
        std::env::current_dir()
            .map_err(|err| format!("failed to resolve current directory: {err}"))?
            .join(path)
    };
    Ok(std::fs::canonicalize(&absolute).unwrap_or(absolute))
}

fn cached_response(
    root: &Path,
    relative_path: String,
    cached: CachedAudio,
    model: TtsModelId,
    voice: TtsVoiceName,
) -> Option<TtsSynthesizeResponse> {
    let duration_sec = wav_duration_sec(&cached.wav_bytes).ok()?;
    let waveform_peaks = extract_wav_peaks(&cached.wav_bytes).ok()?;
    let chunks_count = cached
        .metadata
        .as_ref()
        .map(|meta| meta.chunks_count)
        .filter(|count| *count > 0)
        .unwrap_or(1);

    let today = quota_cache::today_utc();
    let _ = quota_cache::record_cache_hit(Some(root), &today);

    Some(TtsSynthesizeResponse {
        audio_path: cached.wav_path.to_string_lossy().into_owned(),
        relative_path,
        duration_sec,
        waveform_peaks,
        cached: true,
        chunks_count,
        model,
        voice,
    })
}

/// Synthesize `request.text` (or return a cached result) as a 24kHz mono WAV.
#[tauri::command]
pub async fn tts_synthesize(
    request: TtsSynthesizeRequest,
) -> Result<TtsSynthesizeResponse, String> {
    let root = resolve_project_root(&request.project_root)?;
    let model_str = model_wire_id(request.model);
    let voice_str = voice_wire_name(request.voice);
    let key = quota_cache::cache_key(
        model_str,
        voice_str,
        request.style_prompt.as_deref(),
        &request.text,
    );
    let relative_path = quota_cache::relative_audio_path(&key);

    if let Some(cached) = quota_cache::lookup_cache(&root, &key) {
        if let Some(response) = cached_response(
            &root,
            relative_path.clone(),
            cached,
            request.model,
            request.voice,
        ) {
            return Ok(response);
        }
        // Corrupt cache entries fall through to a fresh synthesis.
        let _ = std::fs::remove_file(quota_cache::cache_wav_path(&root, &key));
        let _ = std::fs::remove_file(quota_cache::cache_metadata_path(&root, &key));
    }

    if request.text.trim().is_empty() {
        return Err("TTS text cannot be empty".to_string());
    }

    let resolved_key = resolve_api_key()?.ok_or_else(|| GeminiError::MissingApiKey.to_string())?;
    let (api_key, _source) = resolved_key;

    let chunks = chunk_script(&request.text);
    if chunks.is_empty() {
        return Err("TTS text cannot be empty".to_string());
    }

    let client = build_http_client()?;
    let today = quota_cache::today_utc();
    let mut wav_chunks: Vec<Vec<u8>> = Vec::with_capacity(chunks.len());

    for chunk in &chunks {
        match gemini_client::synthesize_chunk(
            &client,
            &api_key,
            request.model,
            request.voice,
            chunk,
            request.style_prompt.as_deref(),
        )
        .await
        {
            Ok(mut parts) => {
                if parts.is_empty() {
                    let message =
                        "INVALID_TTS_RESPONSE:chunk produced no audio".to_string();
                    let _ = quota_cache::record_error(Some(&root), &today, &message, None);
                    return Err(message);
                }
                wav_chunks.append(&mut parts);
                let _ = quota_cache::record_request(Some(&root), &today);
            }
            Err(err) => {
                let retry_after = match &err {
                    GeminiError::RateLimited {
                        retry_after_sec, ..
                    } => Some(*retry_after_sec),
                    _ => None,
                };
                let _ = quota_cache::record_error(
                    Some(&root),
                    &today,
                    &err.to_string(),
                    retry_after,
                );
                return Err(err.to_string());
            }
        }
    }

    let stitched = stitch_wav_chunks(&wav_chunks)?;
    let duration_sec = wav_duration_sec(&stitched)?;
    let waveform_peaks = extract_wav_peaks(&stitched)?;

    let metadata = CacheMetadata::new(
        key.clone(),
        model_str,
        voice_str,
        request.style_prompt.clone(),
        duration_sec,
        chunks.len(),
    );
    let wav_path = quota_cache::store_cache(&root, &key, &stitched, &metadata)?;

    Ok(TtsSynthesizeResponse {
        audio_path: wav_path.to_string_lossy().into_owned(),
        relative_path,
        duration_sec,
        waveform_peaks,
        cached: false,
        chunks_count: chunks.len(),
        model: request.model,
        voice: request.voice,
    })
}

/// Return persisted quota status for a project (or the config dir when omitted).
#[tauri::command]
pub fn tts_get_quota(project_root: Option<String>) -> Result<TtsQuotaStatus, String> {
    let root = match project_root
        .as_deref()
        .map(str::trim)
        .filter(|path| !path.is_empty())
    {
        Some(path) => Some(resolve_project_root(path)?),
        None => None,
    };
    Ok(quota_cache::load_quota(root.as_deref()))
}

/// Save the Gemini API key to `~/.config/cutcode-studio/secrets.json` (mode 0600).
#[tauri::command]
pub fn tts_save_api_key(api_key: String) -> Result<TtsApiKeyStatus, String> {
    gemini_client::save_api_key(&api_key)
}

/// Report whether a Gemini API key is configured (masked), and its source.
#[tauri::command]
pub fn tts_get_api_key_status() -> Result<TtsApiKeyStatus, String> {
    gemini_client::api_key_status()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::tts::TtsKeySource;
    use crate::tts::quota_cache::load_quota_for_date;
    use crate::tts::wav_stitcher::{encode_wav, WAVEFORM_BUCKETS};

    #[test]
    fn resolve_project_root_rejects_empty_and_absolutizes_relative() {
        assert!(resolve_project_root("  ").is_err());
        let root = resolve_project_root("some/relative/dir").unwrap();
        assert!(root.is_absolute());
        assert!(root.ends_with("some/relative/dir"));
    }

    #[tokio::test]
    async fn cache_hit_returns_cached_response_without_network_or_key() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let text = "Hello <short pause> cached world!";
        let key = quota_cache::cache_key(
            "gemini-3.8-flash-lite-tts",
            "Kore",
            None,
            text,
        );

        let samples = vec![16_384i16; 24_000]; // 1 second at half-scale
        let wav = encode_wav(&samples, 24_000, 1);
        let metadata = CacheMetadata::new(
            key.clone(),
            "gemini-3.8-flash-lite-tts",
            "Kore",
            None,
            1.0,
            2,
        );
        quota_cache::store_cache(root, &key, &wav, &metadata).unwrap();

        let request = TtsSynthesizeRequest {
            project_root: root.to_string_lossy().into_owned(),
            text: text.to_string(),
            model: TtsModelId::Gemini38FlashLiteTts,
            voice: TtsVoiceName::Kore,
            style_prompt: None,
        };
        let response = tts_synthesize(request).await.unwrap();

        assert!(response.cached);
        assert_eq!(response.chunks_count, 2);
        assert_eq!(response.duration_sec, 1.0);
        assert_eq!(response.waveform_peaks.len(), WAVEFORM_BUCKETS);
        assert_eq!(response.model, TtsModelId::Gemini38FlashLiteTts);
        assert_eq!(response.voice, TtsVoiceName::Kore);
        assert_eq!(
            response.relative_path,
            format!(".cache/tts/{key}.wav")
        );
        assert!(Path::new(&response.audio_path).is_file());
        assert!(Path::new(&response.audio_path).is_absolute());

        let quota = load_quota_for_date(Some(root), &quota_cache::today_utc());
        assert_eq!(quota.cache_hits_today, 1);
        assert_eq!(quota.requests_today, 0);
    }

    #[tokio::test]
    async fn cache_miss_with_empty_text_errors_before_api_call() {
        let tmp = tempfile::tempdir().unwrap();
        let request = TtsSynthesizeRequest {
            project_root: tmp.path().to_string_lossy().into_owned(),
            text: "   ".to_string(),
            model: TtsModelId::Gemini38FlashLiteTts,
            voice: TtsVoiceName::Puck,
            style_prompt: Some("calm".to_string()),
        };
        let err = tts_synthesize(request).await.unwrap_err();
        assert!(err.contains("empty"));
    }

    #[test]
    fn quota_command_reads_project_scoped_status() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_string_lossy().into_owned();
        quota_cache::record_request(Some(tmp.path()), &quota_cache::today_utc()).unwrap();

        let status = tts_get_quota(Some(root)).unwrap();
        assert_eq!(status.requests_today, 1);
        assert_eq!(status.estimated_limit, 100);
        assert_eq!(status.date, quota_cache::today_utc());
    }

    #[test]
    fn public_constants_and_key_source_are_wired() {
        assert_eq!(WAVEFORM_BUCKETS, 200);
        assert_eq!(quota_cache::DEFAULT_ESTIMATED_LIMIT, 100);
        assert_eq!(chunker::DEFAULT_MAX_CHUNK_CHARS, 1200);
        assert_eq!(gemini_client::GEMINI_TTS_ENDPOINT,
            "https://generativelanguage.googleapis.com/v1beta/interactions");
        let none = TtsApiKeyStatus {
            configured: false,
            source: TtsKeySource::None,
            masked_key: None,
        };
        assert!(!none.configured);
    }
}
