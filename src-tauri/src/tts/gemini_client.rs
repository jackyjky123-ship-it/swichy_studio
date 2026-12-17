//! Gemini Interactions REST client for TTS, API-key storage and response parsing.
//!
//! Requests go to `POST https://generativelanguage.googleapis.com/v1beta/interactions`
//! and authenticate with the standard `x-goog-api-key` header.
//!
//! API keys resolve from the `GEMINI_API_KEY` environment variable first, then
//! from `~/.config/cutcode-studio/secrets.json` (`{"gemini_api_key":"..."}`,
//! mode `0600`).

use crate::models::tts::{TtsApiKeyStatus, TtsKeySource, TtsModelId, TtsVoiceName};
use crate::tts::wav_stitcher::{normalize_pcm_or_wav, TTS_SAMPLE_RATE};
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use base64::Engine;
use chrono::{DateTime, Utc};
use serde_json::{json, Map, Value};
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Interactions REST endpoint used for speech synthesis.
pub const GEMINI_TTS_ENDPOINT: &str = "https://generativelanguage.googleapis.com/v1beta/interactions";
/// Environment variable checked for a Gemini API key.
pub const GEMINI_API_KEY_ENV: &str = "GEMINI_API_KEY";
/// Secrets file name inside the CutCode config directory.
pub const SECRETS_FILE_NAME: &str = "secrets.json";
/// JSON field holding the Gemini API key inside `secrets.json`.
pub const SECRETS_KEY_FIELD: &str = "gemini_api_key";
/// Default retry delay when a 429 response carries no usable hint.
pub const DEFAULT_RETRY_AFTER_SEC: u64 = 60;
/// Request timeout for a single chunk synthesis call.
pub const REQUEST_TIMEOUT_SEC: u64 = 120;

static SECRET_TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Wire model identifier for the Interactions API.
pub fn model_wire_id(model: TtsModelId) -> &'static str {
    match model {
        TtsModelId::Gemini38FlashLiteTts => "gemini-3.8-flash-lite-tts",
        TtsModelId::Gemini38FlashTts => "gemini-3.8-flash-tts",
    }
}

/// Wire voice name for the Interactions API.
pub fn voice_wire_name(voice: TtsVoiceName) -> &'static str {
    match voice {
        TtsVoiceName::Kore => "Kore",
        TtsVoiceName::Puck => "Puck",
        TtsVoiceName::Charon => "Charon",
        TtsVoiceName::Fenrir => "Fenrir",
        TtsVoiceName::Aoede => "Aoede",
        TtsVoiceName::Leda => "Leda",
        TtsVoiceName::Orus => "Orus",
        TtsVoiceName::Zephyr => "Zephyr",
    }
}

/// Structured errors returned by TTS client operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeminiError {
    RateLimited { retry_after_sec: u64, message: String },
    Api { status: u16, message: String },
    InvalidResponse(String),
    Network(String),
    MissingApiKey,
}

impl fmt::Display for GeminiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GeminiError::RateLimited {
                retry_after_sec,
                message,
            } => write!(f, "RATE_LIMITED:{retry_after_sec}:{message}"),
            GeminiError::Api { status, message } => {
                write!(f, "GEMINI_API_ERROR:{status}:{message}")
            }
            GeminiError::InvalidResponse(message) => {
                write!(f, "INVALID_TTS_RESPONSE:{message}")
            }
            GeminiError::Network(message) => write!(f, "TTS_NETWORK_ERROR:{message}"),
            GeminiError::MissingApiKey => write!(
                f,
                "Gemini API key not configured. Set GEMINI_API_KEY or save a key in Speech settings."
            ),
        }
    }
}

impl std::error::Error for GeminiError {}

/// Build the JSON request body for one Interactions TTS call.
pub fn build_request_body(
    model: TtsModelId,
    voice: TtsVoiceName,
    text: &str,
    style_prompt: Option<&str>,
) -> Value {
    let mut body = json!({
        "model": model_wire_id(model),
        "input": text,
        "response_modalities": ["AUDIO"],
        "generation_config": {
            "speech_config": {
                "voice": voice_wire_name(voice),
                "language_code": "en-US",
                "sample_rate_hertz": TTS_SAMPLE_RATE,
            }
        }
    });

    if let Some(style) = style_prompt.map(str::trim).filter(|s| !s.is_empty()) {
        body["system_instruction"] = json!(style);
    }
    body
}

/// Create a reqwest client configured with a sensible timeout.
pub fn build_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SEC))
        .build()
        .map_err(|err| format!("failed to create HTTP client: {err}"))
}

// --- Response parsing ------------------------------------------------------

fn sanitize_message(message: &str) -> String {
    message.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn json_error_message(value: &Value) -> Option<String> {
    let candidates = [
        value.get("error").and_then(|e| e.get("message")),
        value.get("error").and_then(|e| e.as_str().map(|_| e)),
        value.get("message"),
    ];
    for candidate in candidates.into_iter().flatten() {
        if let Some(text) = candidate.as_str() {
            let cleaned = sanitize_message(text);
            if !cleaned.is_empty() {
                return Some(cleaned);
            }
        }
    }
    if let Some(details) = value
        .get("error")
        .and_then(|e| e.get("details"))
        .and_then(|d| d.as_array())
    {
        for detail in details {
            if let Some(text) = detail.get("message").and_then(|m| m.as_str()) {
                let cleaned = sanitize_message(text);
                if !cleaned.is_empty() {
                    return Some(cleaned);
                }
            }
        }
    }
    None
}

fn is_audio_mime(mime: &str) -> bool {
    let lower = mime.to_ascii_lowercase();
    lower.contains("audio")
        || lower.contains("pcm")
        || lower.contains("l16")
        || lower.contains("wav")
        || lower.contains("linear")
}

fn is_audio_key(key: &str) -> bool {
    matches!(
        key,
        "audio"
            | "audio_content"
            | "audiocontent"
            | "output_audio"
            | "outputaudio"
            | "audio_data"
            | "audiodata"
            | "audio_base64"
            | "audiobase64"
            | "inline_audio"
            | "inlineaudio"
            | "pcm"
            | "wav"
            | "base64"
    )
}

fn is_container_key(key: &str) -> bool {
    matches!(
        key,
        "inline_data"
            | "inlinedata"
            | "part"
            | "parts"
            | "content"
            | "contents"
            | "outputs"
            | "output"
            | "steps"
            | "response"
            | "result"
            | "message"
            | "candidates"
    )
}

fn collect_audio_candidates(value: &Value, audio_context: bool, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            let type_audio = ["type", "kind", "mime_type", "mimeType", "modality"]
                .iter()
                .filter_map(|key| map.get(*key).and_then(|value| value.as_str()))
                .any(is_audio_mime);
            let context = audio_context || type_audio;

            for (key, child) in map {
                let key_lower = key.to_ascii_lowercase();
                if let Some(text) = child.as_str() {
                    let is_audio_data = is_audio_key(&key_lower)
                        || (matches!(key_lower.as_str(), "data" | "b64" | "encoded")
                            && context);
                    if is_audio_data {
                        out.push(text.to_string());
                    }
                } else if child.is_object() || child.is_array() {
                    let child_context =
                        context || is_audio_key(&key_lower) || is_container_key(&key_lower);
                    collect_audio_candidates(child, child_context, out);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_audio_candidates(item, audio_context, out);
            }
        }
        _ => {}
    }
}

fn decode_base64_audio(candidate: &str) -> Option<Vec<u8>> {
    let trimmed = candidate.trim();
    if trimmed.is_empty() {
        return None;
    }
    let payload = if let Some(rest) = trimmed.strip_prefix("data:") {
        rest.split_once(',').map(|(_, data)| data).unwrap_or("")
    } else {
        trimmed
    };
    let compact: String = payload.chars().filter(|ch| !ch.is_whitespace()).collect();
    if compact.is_empty() {
        return None;
    }
    STANDARD
        .decode(compact.as_bytes())
        .or_else(|_| STANDARD_NO_PAD.decode(compact.as_bytes()))
        .ok()
}

/// Extract decoded audio chunks (normalized to WAV) from an Interactions JSON value.
pub fn extract_audio_from_response_value(value: &Value) -> Result<Vec<Vec<u8>>, String> {
    let mut candidates = Vec::new();
    collect_audio_candidates(value, false, &mut candidates);

    // Fallback for a bare base64 WAV string (e.g. `{"data":"UklGR..."}` at top level).
    if candidates.is_empty() {
        if let Some(text) = value
            .get("data")
            .or_else(|| value.get("audio"))
            .or_else(|| value.get("base64"))
            .and_then(|v| v.as_str())
        {
            candidates.push(text.to_string());
        }
    }

    let mut decoded = Vec::new();
    for candidate in candidates {
        let Some(bytes) = decode_base64_audio(&candidate) else {
            continue;
        };
        if bytes.is_empty() {
            continue;
        }
        let wav = normalize_pcm_or_wav(bytes)?;
        decoded.push(wav);
    }

    if decoded.is_empty() {
        if let Some(message) = json_error_message(value) {
            return Err(format!("Gemini TTS API error: {message}"));
        }
        return Err("Gemini TTS response did not contain base64 audio data".to_string());
    }
    Ok(decoded)
}

/// Parse an Interactions API success response body into normalized WAV chunks.
pub fn parse_interactions_response(body: &str) -> Result<Vec<Vec<u8>>, String> {
    let value: Value = serde_json::from_str(body)
        .map_err(|err| format!("invalid Gemini TTS JSON response: {err}"))?;
    extract_audio_from_response_value(&value)
}

// --- 429 / error parsing ---------------------------------------------------

fn duration_hint_to_secs(text: &str) -> Option<u64> {
    let trimmed = text.trim().trim_end_matches('s').trim();
    let value: f64 = trimmed.parse().ok()?;
    if !value.is_finite() || value < 0.0 {
        return None;
    }
    Some(value.ceil() as u64)
}

fn find_retry_hint_in_json(value: &Value) -> Option<u64> {
    match value {
        Value::Object(map) => {
            for key in [
                "retryDelay",
                "retry_delay",
                "retryAfter",
                "retry_after",
                "retryAfterSec",
                "retry_after_sec",
            ] {
                if let Some(field) = map.get(key) {
                    if let Some(secs) = field.as_u64() {
                        return Some(secs);
                    }
                    if let Some(secs) = field.as_f64().filter(|v| v.is_finite() && *v >= 0.0) {
                        return Some(secs.ceil() as u64);
                    }
                    if let Some(text) = field.as_str() {
                        if let Some(secs) = duration_hint_to_secs(text) {
                            return Some(secs);
                        }
                    }
                }
            }
            for child in map.values() {
                if let Some(secs) = find_retry_hint_in_json(child) {
                    return Some(secs);
                }
            }
            None
        }
        Value::Array(items) => items.iter().find_map(find_retry_hint_in_json),
        _ => None,
    }
}

/// Parse the retry delay in seconds from a `Retry-After` header and/or JSON body.
pub fn parse_retry_after_sec(header_value: Option<&str>, body: &Value) -> u64 {
    if let Some(header) = header_value {
        let trimmed = header.trim();
        if let Ok(secs) = trimmed.parse::<u64>() {
            return secs;
        }
        if let Ok(date) = DateTime::parse_from_rfc2822(trimmed) {
            let delta = (date.with_timezone(&Utc) - Utc::now()).num_seconds();
            if delta > 0 {
                return delta as u64;
            }
        }
    }
    if let Some(secs) = find_retry_hint_in_json(body) {
        return secs;
    }
    DEFAULT_RETRY_AFTER_SEC
}

/// Build the structured 429 error (`RATE_LIMITED:<secs>:<msg>`).
pub fn parse_rate_limited_error(retry_after_header: Option<&str>, body: &str) -> GeminiError {
    let parsed: Option<Value> = serde_json::from_str(body).ok();
    let retry_after_sec = match &parsed {
        Some(value) => parse_retry_after_sec(retry_after_header, value),
        None => {
            if let Some(header) = retry_after_header.and_then(|h| h.trim().parse::<u64>().ok()) {
                header
            } else {
                DEFAULT_RETRY_AFTER_SEC
            }
        }
    };
    let message = parsed
        .as_ref()
        .and_then(json_error_message)
        .or_else(|| {
            let cleaned = sanitize_message(body);
            if cleaned.is_empty() {
                None
            } else {
                Some(cleaned)
            }
        })
        .unwrap_or_else(|| "Rate limited by Gemini TTS API".to_string());
    GeminiError::RateLimited {
        retry_after_sec,
        message,
    }
}

fn parse_api_error(status: u16, body: &str) -> GeminiError {
    let message = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| json_error_message(&value))
        .unwrap_or_else(|| {
            let cleaned = sanitize_message(body);
            if cleaned.is_empty() {
                format!("HTTP {status}")
            } else {
                cleaned
            }
        });
    GeminiError::Api { status, message }
}

// --- HTTP synthesis --------------------------------------------------------

/// Send one TTS request to the public Gemini Interactions endpoint.
pub async fn synthesize_chunk(
    client: &reqwest::Client,
    api_key: &str,
    model: TtsModelId,
    voice: TtsVoiceName,
    text: &str,
    style_prompt: Option<&str>,
) -> Result<Vec<Vec<u8>>, GeminiError> {
    synthesize_chunk_at(
        client,
        GEMINI_TTS_ENDPOINT,
        api_key,
        model,
        voice,
        text,
        style_prompt,
    )
    .await
}

/// Send one TTS request to an explicit endpoint (used for tests/proxies).
pub async fn synthesize_chunk_at(
    client: &reqwest::Client,
    endpoint: &str,
    api_key: &str,
    model: TtsModelId,
    voice: TtsVoiceName,
    text: &str,
    style_prompt: Option<&str>,
) -> Result<Vec<Vec<u8>>, GeminiError> {
    let key = api_key.trim();
    if key.is_empty() {
        return Err(GeminiError::MissingApiKey);
    }
    let body = build_request_body(model, voice, text, style_prompt);
    let response = client
        .post(endpoint)
        .header("x-goog-api-key", key)
        .header("content-type", "application/json")
        .json(&body)
        .send()
        .await
        .map_err(|err| GeminiError::Network(err.to_string()))?;

    let status = response.status().as_u16();
    let retry_header = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok())
        .map(str::to_string);
    let response_body = response
        .text()
        .await
        .map_err(|err| GeminiError::Network(err.to_string()))?;

    if status == 429 {
        return Err(parse_rate_limited_error(
            retry_header.as_deref(),
            &response_body,
        ));
    }
    if !(200..300).contains(&status) {
        return Err(parse_api_error(status, &response_body));
    }

    parse_interactions_response(&response_body).map_err(GeminiError::InvalidResponse)
}

// --- API key storage -------------------------------------------------------

/// Default config directory (`~/.config/cutcode-studio`, override with
/// `CUTCODE_CONFIG_DIR`).
pub fn config_dir() -> Result<PathBuf, String> {
    if let Ok(overridden) = std::env::var("CUTCODE_CONFIG_DIR") {
        let trimmed = overridden.trim();
        if !trimmed.is_empty() {
            return Ok(PathBuf::from(trimmed));
        }
    }
    dirs::config_dir()
        .map(|dir| dir.join("cutcode-studio"))
        .or_else(|| {
            dirs::home_dir().map(|home| home.join(".config").join("cutcode-studio"))
        })
        .ok_or_else(|| "could not determine CutCode config directory".to_string())
}

/// Secrets file path inside an explicit config directory (injectable for tests).
pub fn secrets_file_path_in(config_dir: &Path) -> PathBuf {
    config_dir.join(SECRETS_FILE_NAME)
}

/// Secrets file path in the user's real CutCode config directory.
pub fn secrets_file_path() -> Result<PathBuf, String> {
    Ok(secrets_file_path_in(&config_dir()?))
}

/// Mask an API key as `first4...last4`.
pub fn mask_api_key(api_key: &str) -> Option<String> {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        return None;
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() > 6 {
        let prefix: String = chars[..4].iter().collect();
        let suffix: String = chars[chars.len() - 4..].iter().collect();
        Some(format!("{prefix}...{suffix}"))
    } else {
        Some("...".to_string())
    }
}

/// Read `gemini_api_key` from a secrets file, trimming whitespace.
pub fn read_api_key_from_file(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let value: Value = serde_json::from_str(&raw).ok()?;
    let key = value.get(SECRETS_KEY_FIELD)?.as_str()?.trim();
    if key.is_empty() {
        None
    } else {
        Some(key.to_string())
    }
}

/// Resolve an API key from an explicit env candidate + secrets file path.
pub fn resolve_api_key_with(
    env_value: Option<&str>,
    secrets_path: &Path,
) -> Option<(String, TtsKeySource)> {
    if let Some(env_key) = env_value.map(str::trim).filter(|key| !key.is_empty()) {
        return Some((env_key.to_string(), TtsKeySource::Env));
    }
    read_api_key_from_file(secrets_path)
        .map(|key| (key, TtsKeySource::SecretsFile))
}

/// Resolve the configured API key (env var first, then secrets file).
pub fn resolve_api_key() -> Result<Option<(String, TtsKeySource)>, String> {
    let path = secrets_file_path()?;
    let env_value = std::env::var(GEMINI_API_KEY_ENV).ok();
    Ok(resolve_api_key_with(env_value.as_deref(), &path))
}

/// Build a [`TtsApiKeyStatus`] from an explicit env candidate + secrets file path.
pub fn api_key_status_from(
    env_value: Option<&str>,
    secrets_path: &Path,
) -> TtsApiKeyStatus {
    match resolve_api_key_with(env_value, secrets_path) {
        Some((key, source)) => TtsApiKeyStatus {
            configured: true,
            source,
            masked_key: mask_api_key(&key),
        },
        None => TtsApiKeyStatus {
            configured: false,
            source: TtsKeySource::None,
            masked_key: None,
        },
    }
}

/// Current API key status using the process environment + real secrets path.
pub fn api_key_status() -> Result<TtsApiKeyStatus, String> {
    let path = secrets_file_path()?;
    let env_value = std::env::var(GEMINI_API_KEY_ENV).ok();
    Ok(api_key_status_from(env_value.as_deref(), &path))
}

fn write_secret_json(path: &Path, value: &Value) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("invalid secrets path: {}", path.display()))?;
    fs::create_dir_all(parent).map_err(|err| err.to_string())?;

    let sequence = SECRET_TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("invalid secrets file name: {}", path.display()))?;
    let tmp_path = parent.join(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        sequence
    ));

    let mut content = serde_json::to_string_pretty(value).map_err(|err| err.to_string())?;
    content.push('\n');

    let write_result = (|| -> std::io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp_path)?;
        file.write_all(content.as_bytes())?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err.to_string());
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600));
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err.to_string());
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }

    Ok(())
}

/// Save `api_key` to an explicit secrets file path (`0600` on Unix).
///
/// Preserves any other keys already present in the file. An empty key clears
/// the stored value (the file is still written with a safe mode).
pub fn save_api_key_to_path(path: &Path, api_key: &str) -> Result<TtsApiKeyStatus, String> {
    let trimmed = api_key.trim();

    let mut map: Map<String, Value> = fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    map.insert(SECRETS_KEY_FIELD.to_string(), json!(trimmed));
    write_secret_json(path, &Value::Object(map))?;

    if trimmed.is_empty() {
        Ok(TtsApiKeyStatus {
            configured: false,
            source: TtsKeySource::None,
            masked_key: None,
        })
    } else {
        Ok(TtsApiKeyStatus {
            configured: true,
            source: TtsKeySource::SecretsFile,
            masked_key: mask_api_key(trimmed),
        })
    }
}

/// Save `api_key` to the real secrets file (`~/.config/cutcode-studio/secrets.json`).
pub fn save_api_key(api_key: &str) -> Result<TtsApiKeyStatus, String> {
    let path = secrets_file_path()?;
    save_api_key_to_path(&path, api_key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tts::wav_stitcher::{encode_wav, is_riff_wav, parse_wav};
    use base64::engine::general_purpose::STANDARD;

    fn sample_wav_bytes() -> Vec<u8> {
        encode_wav(&[0, 1000, -1000, 2000], TTS_SAMPLE_RATE, 1)
    }

    #[test]
    fn request_body_includes_model_voice_text_and_style() {
        let body = build_request_body(
            TtsModelId::Gemini38FlashLiteTts,
            TtsVoiceName::Kore,
            "Hello <short pause> world",
            Some("warm narrator"),
        );
        assert_eq!(body["model"], "gemini-3.8-flash-lite-tts");
        assert_eq!(body["input"], "Hello <short pause> world");
        assert_eq!(body["response_modalities"][0], "AUDIO");
        assert_eq!(body["generation_config"]["speech_config"]["voice"], "Kore");
        assert_eq!(body["system_instruction"], "warm narrator");

        let body_no_style = build_request_body(
            TtsModelId::Gemini38FlashTts,
            TtsVoiceName::Zephyr,
            "Hi",
            Some("   "),
        );
        assert_eq!(body_no_style["model"], "gemini-3.8-flash-tts");
        assert!(body_no_style.get("system_instruction").is_none());
    }

    #[test]
    fn parses_outputs_audio_block_with_wav_base64() {
        let wav = sample_wav_bytes();
        let response = json!({
            "id": "int_123",
            "status": "completed",
            "outputs": [
                {
                    "type": "audio",
                    "mime_type": "audio/wav",
                    "data": STANDARD.encode(&wav)
                }
            ]
        });
        let chunks = parse_interactions_response(&response.to_string()).unwrap();
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0], wav);
    }

    #[test]
    fn parses_inline_data_raw_pcm_and_wraps_as_wav() {
        let pcm = [0x00u8, 0x04, 0x00, 0xFC]; // 1024, -1024
        let response = json!({
            "candidates": [{
                "content": {
                    "parts": [{
                        "inlineData": {
                            "mimeType": "audio/L16;rate=24000",
                            "data": STANDARD.encode(pcm)
                        }
                    }]
                }
            }]
        });
        let chunks = parse_interactions_response(&response.to_string()).unwrap();
        assert_eq!(chunks.len(), 1);
        assert!(is_riff_wav(&chunks[0]));
        let parsed = parse_wav(&chunks[0]).unwrap();
        assert_eq!(parsed.samples, vec![1024, -1024]);
    }

    #[test]
    fn parses_top_level_audio_content_and_nested_output_audio() {
        let wav = sample_wav_bytes();
        let encoded = STANDARD.encode(&wav);

        let shape_a = json!({ "audio_content": encoded });
        assert_eq!(
            parse_interactions_response(&shape_a.to_string()).unwrap()[0],
            wav
        );

        let shape_b = json!({
            "output": {
                "audio": {
                    "data": encoded
                }
            }
        });
        assert_eq!(
            parse_interactions_response(&shape_b.to_string()).unwrap()[0],
            wav
        );

        let shape_c = json!({
            "steps": [{
                "type": "model_output",
                "content": [{ "type": "audio", "data": encoded }]
            }]
        });
        assert_eq!(
            parse_interactions_response(&shape_c.to_string()).unwrap()[0],
            wav
        );
    }

    #[test]
    fn parses_multiple_audio_blocks_in_order() {
        let wav_a = encode_wav(&[1, 2, 3], TTS_SAMPLE_RATE, 1);
        let wav_b = encode_wav(&[4, 5], TTS_SAMPLE_RATE, 1);
        let response = json!({
            "outputs": [
                { "type": "audio", "data": STANDARD.encode(&wav_a) },
                { "type": "audio", "data": STANDARD.encode(&wav_b) }
            ]
        });
        let chunks = parse_interactions_response(&response.to_string()).unwrap();
        assert_eq!(chunks, vec![wav_a, wav_b]);
    }

    #[test]
    fn parses_error_shaped_and_invalid_responses() {
        let error_body = json!({
            "error": { "code": 400, "message": "Invalid speech config" }
        });
        let err = parse_interactions_response(&error_body.to_string()).unwrap_err();
        assert!(err.contains("Invalid speech config"));

        let no_audio = json!({ "status": "completed", "outputs": [] });
        assert!(parse_interactions_response(&no_audio.to_string()).is_err());

        assert!(parse_interactions_response("not json").is_err());
    }

    #[test]
    fn parses_429_with_retry_after_header() {
        let body = json!({
            "error": {
                "code": 429,
                "message": "Resource has been exhausted.\nPlease retry later."
            }
        })
        .to_string();
        let err = parse_rate_limited_error(Some("42"), &body);
        assert!(matches!(
            err,
            GeminiError::RateLimited {
                retry_after_sec: 42,
                ..
            }
        ));
        let rendered = err.to_string();
        assert!(rendered.starts_with("RATE_LIMITED:42:"));
        assert!(rendered.contains("Resource has been exhausted."));
        assert!(!rendered.contains('\n'));
    }

    #[test]
    fn parses_429_with_json_retry_delay_and_default_fallback() {
        let body = json!({
            "error": {
                "code": 429,
                "message": "Quota exceeded",
                "details": [{ "retryDelay": "37s" }]
            }
        })
        .to_string();
        let err = parse_rate_limited_error(None, &body);
        assert_eq!(
            err,
            GeminiError::RateLimited {
                retry_after_sec: 37,
                message: "Quota exceeded".to_string(),
            }
        );
        assert!(err.to_string().starts_with("RATE_LIMITED:37:"));

        let plain = parse_rate_limited_error(None, "too many requests");
        assert_eq!(
            plain,
            GeminiError::RateLimited {
                retry_after_sec: DEFAULT_RETRY_AFTER_SEC,
                message: "too many requests".to_string(),
            }
        );
    }

    #[test]
    fn api_key_masking_matches_contract() {
        assert_eq!(
            mask_api_key("AIzaSyTESTKEY1234"),
            Some("AIza...1234".to_string())
        );
        assert_eq!(mask_api_key("   "), None);
        assert_eq!(mask_api_key("short"), Some("...".to_string()));
    }

    #[test]
    fn secrets_file_round_trip_and_status_resolution() {
        let tmp = tempfile::tempdir().unwrap();
        let path = secrets_file_path_in(tmp.path());

        assert!(read_api_key_from_file(&path).is_none());
        let status = api_key_status_from(None, &path);
        assert!(!status.configured);
        assert_eq!(status.source, TtsKeySource::None);

        // Pre-existing unrelated key should be preserved.
        fs::write(
            &path,
            serde_json::to_string(&json!({ "other": "keep" })).unwrap(),
        )
        .unwrap();

        let saved = save_api_key_to_path(&path, "  AIzaSyTESTKEY1234  ").unwrap();
        assert!(saved.configured);
        assert_eq!(saved.source, TtsKeySource::SecretsFile);
        assert_eq!(saved.masked_key.as_deref(), Some("AIza...1234"));

        let raw: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(raw["gemini_api_key"], "AIzaSyTESTKEY1234");
        assert_eq!(raw["other"], "keep");

        assert_eq!(
            read_api_key_from_file(&path).as_deref(),
            Some("AIzaSyTESTKEY1234")
        );
        let file_status = api_key_status_from(None, &path);
        assert!(file_status.configured);
        assert_eq!(file_status.source, TtsKeySource::SecretsFile);
        assert_eq!(file_status.masked_key.as_deref(), Some("AIza...1234"));

        // Environment variable takes precedence when present.
        let env_status = api_key_status_from(Some("ENVKEY_ABCDEFGH"), &path);
        assert_eq!(env_status.source, TtsKeySource::Env);
        assert_eq!(env_status.masked_key.as_deref(), Some("ENVK...EFGH"));
        assert_eq!(
            resolve_api_key_with(Some("ENVKEY_ABCDEFGH"), &path).unwrap().0,
            "ENVKEY_ABCDEFGH"
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            let children: Vec<_> = fs::read_dir(tmp.path())
                .unwrap()
                .filter_map(|entry| entry.ok())
                .collect();
            assert_eq!(children.len(), 1, "no temp files should remain");
        }
    }

    #[test]
    fn empty_saved_key_clears_status() {
        let tmp = tempfile::tempdir().unwrap();
        let path = secrets_file_path_in(tmp.path());
        save_api_key_to_path(&path, "AIzaSyTESTKEY1234").unwrap();
        let cleared = save_api_key_to_path(&path, "   ").unwrap();
        assert!(!cleared.configured);
        assert_eq!(cleared.source, TtsKeySource::None);
        assert!(read_api_key_from_file(&path).is_none());
    }
}
