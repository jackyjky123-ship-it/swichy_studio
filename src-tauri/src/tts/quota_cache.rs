//! Local SHA-256 audio cache and persisted daily quota counters.
//!
//! Cache layout inside a project:
//! ```text
//! <projectRoot>/.cache/tts/<sha256>.wav
//! <projectRoot>/.cache/tts/<sha256>.json   (metadata)
//! <projectRoot>/.cache/tts/quota.json      (daily quota counter)
//! ```
//! All writes go through a temp file + atomic rename.

use crate::models::tts::TtsQuotaStatus;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// Project-relative TTS cache directory.
pub const CACHE_DIR_REL: &str = ".cache/tts";
/// Estimated free-tier daily request limit shown in the UI.
pub const DEFAULT_ESTIMATED_LIMIT: u32 = 100;
/// File name of the persisted quota counter.
pub const QUOTA_FILE_NAME: &str = "quota.json";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
static QUOTA_LOCK: Mutex<()> = Mutex::new(());

fn lock_quota() -> std::sync::MutexGuard<'static, ()> {
    QUOTA_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Today's UTC date in `YYYY-MM-DD` form.
pub fn today_utc() -> String {
    Utc::now().format("%Y-%m-%d").to_string()
}

/// Cache directory for a project root.
pub fn cache_dir(project_root: &Path) -> PathBuf {
    project_root.join(".cache").join("tts")
}

/// Relative path (using forward slashes) for a cache key's WAV file.
pub fn relative_audio_path(key: &str) -> String {
    format!("{CACHE_DIR_REL}/{key}.wav")
}

/// Deterministic SHA-256 hex cache key for (model, voice, stylePrompt, text).
pub fn cache_key(model: &str, voice: &str, style_prompt: Option<&str>, text: &str) -> String {
    let payload = serde_json::json!([model, voice, style_prompt, text]);
    let serialized = serde_json::to_string(&payload).unwrap_or_default();
    let mut hasher = Sha256::new();
    hasher.update(serialized.as_bytes());
    hex::encode(hasher.finalize())
}

/// Metadata stored alongside each cached WAV.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheMetadata {
    #[serde(default = "default_metadata_version")]
    pub version: u32,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub voice: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_prompt: Option<String>,
    #[serde(default)]
    pub duration_sec: f64,
    #[serde(default)]
    pub chunks_count: usize,
    #[serde(default)]
    pub created_at: String,
}

fn default_metadata_version() -> u32 {
    1
}

impl CacheMetadata {
    pub fn new(
        key: impl Into<String>,
        model: impl Into<String>,
        voice: impl Into<String>,
        style_prompt: Option<String>,
        duration_sec: f64,
        chunks_count: usize,
    ) -> Self {
        Self {
            version: default_metadata_version(),
            key: key.into(),
            model: model.into(),
            voice: voice.into(),
            style_prompt,
            duration_sec,
            chunks_count,
            created_at: Utc::now().to_rfc3339(),
        }
    }
}

/// A cache hit loaded from disk.
#[derive(Debug, Clone)]
pub struct CachedAudio {
    pub wav_path: PathBuf,
    pub wav_bytes: Vec<u8>,
    pub metadata: Option<CacheMetadata>,
}

/// Absolute WAV path for a cache key within a project.
pub fn cache_wav_path(project_root: &Path, key: &str) -> PathBuf {
    cache_dir(project_root).join(format!("{key}.wav"))
}

/// Absolute metadata path for a cache key within a project.
pub fn cache_metadata_path(project_root: &Path, key: &str) -> PathBuf {
    cache_dir(project_root).join(format!("{key}.json"))
}

/// Attempt to load a cached WAV (and metadata) for `key`.
pub fn lookup_cache(project_root: &Path, key: &str) -> Option<CachedAudio> {
    let wav_path = cache_wav_path(project_root, key);
    let wav_bytes = fs::read(&wav_path).ok()?;
    if wav_bytes.is_empty() {
        return None;
    }
    let metadata = fs::read_to_string(cache_metadata_path(project_root, key))
        .ok()
        .and_then(|raw| serde_json::from_str::<CacheMetadata>(&raw).ok());
    Some(CachedAudio {
        wav_path,
        wav_bytes,
        metadata,
    })
}

/// Atomically persist a WAV + metadata pair for `key`.
pub fn store_cache(
    project_root: &Path,
    key: &str,
    wav_bytes: &[u8],
    metadata: &CacheMetadata,
) -> Result<PathBuf, String> {
    fs::create_dir_all(cache_dir(project_root)).map_err(|err| err.to_string())?;
    let wav_path = cache_wav_path(project_root, key);
    atomic_write_bytes(&wav_path, wav_bytes)?;
    let mut meta_json =
        serde_json::to_string_pretty(metadata).map_err(|err| err.to_string())?;
    meta_json.push('\n');
    atomic_write_bytes(
        &cache_metadata_path(project_root, key),
        meta_json.as_bytes(),
    )?;
    Ok(wav_path)
}

/// Write `bytes` to `path` through a unique temporary file + rename.
pub fn atomic_write_bytes(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("invalid path: {}", path.display()))?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("invalid file name: {}", path.display()))?;
    fs::create_dir_all(parent).map_err(|err| err.to_string())?;

    let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_path = parent.join(format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        sequence
    ));

    let write_result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp_path)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_result {
        let _ = fs::remove_file(&tmp_path);
        return Err(err.to_string());
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err.to_string());
    }
    Ok(())
}

/// Quota file path for a project root, or the config directory when omitted.
pub fn quota_path(project_root: Option<&Path>) -> Result<PathBuf, String> {
    match project_root {
        Some(root) => Ok(cache_dir(root).join(QUOTA_FILE_NAME)),
        None => Ok(crate::tts::gemini_client::config_dir()?.join(QUOTA_FILE_NAME)),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct QuotaDisk {
    #[serde(default)]
    date: String,
    #[serde(default)]
    requests_today: u32,
    #[serde(default)]
    cache_hits_today: u32,
    #[serde(default = "default_estimated_limit")]
    estimated_limit: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rate_limit_retry_after_sec: Option<u64>,
}

fn default_estimated_limit() -> u32 {
    DEFAULT_ESTIMATED_LIMIT
}

impl QuotaDisk {
    fn fresh(date: &str) -> Self {
        Self {
            date: date.to_string(),
            requests_today: 0,
            cache_hits_today: 0,
            estimated_limit: DEFAULT_ESTIMATED_LIMIT,
            last_error: None,
            rate_limit_retry_after_sec: None,
        }
    }

    fn to_status(&self) -> TtsQuotaStatus {
        TtsQuotaStatus {
            date: self.date.clone(),
            requests_today: self.requests_today,
            cache_hits_today: self.cache_hits_today,
            estimated_limit: self.estimated_limit,
            last_error: self.last_error.clone(),
            rate_limit_retry_after_sec: self.rate_limit_retry_after_sec,
        }
    }
}

fn status_to_disk(status: &TtsQuotaStatus) -> QuotaDisk {
    QuotaDisk {
        date: status.date.clone(),
        requests_today: status.requests_today,
        cache_hits_today: status.cache_hits_today,
        estimated_limit: if status.estimated_limit == 0 {
            DEFAULT_ESTIMATED_LIMIT
        } else {
            status.estimated_limit
        },
        last_error: status.last_error.clone(),
        rate_limit_retry_after_sec: status.rate_limit_retry_after_sec,
    }
}

fn read_disk(path: &Path) -> Option<QuotaDisk> {
    let raw = fs::read_to_string(path).ok()?;
    let mut disk: QuotaDisk = serde_json::from_str(&raw).ok()?;
    if disk.estimated_limit == 0 {
        disk.estimated_limit = DEFAULT_ESTIMATED_LIMIT;
    }
    if disk.date.trim().is_empty() {
        return None;
    }
    Some(disk)
}

fn write_disk(path: &Path, disk: &QuotaDisk) -> Result<(), String> {
    let mut json = serde_json::to_string_pretty(disk).map_err(|err| err.to_string())?;
    json.push('\n');
    atomic_write_bytes(path, json.as_bytes())
}

/// Normalize a quota record for `today`, resetting counters on a new date.
fn normalize_for_date(mut disk: QuotaDisk, today: &str) -> (QuotaDisk, bool) {
    let mut changed = false;
    if disk.estimated_limit == 0 {
        disk.estimated_limit = DEFAULT_ESTIMATED_LIMIT;
        changed = true;
    }
    if disk.date != today {
        disk.date = today.to_string();
        disk.requests_today = 0;
        disk.cache_hits_today = 0;
        disk.last_error = None;
        disk.rate_limit_retry_after_sec = None;
        changed = true;
    }
    (disk, changed)
}

/// Load the quota counter for `today`, resetting when the stored date differs.
pub fn load_quota_for_date(project_root: Option<&Path>, today: &str) -> TtsQuotaStatus {
    let path = match quota_path(project_root) {
        Ok(path) => path,
        Err(_) => return QuotaDisk::fresh(today).to_status(),
    };

    let guard = lock_quota();
    let (disk, changed) = match read_disk(&path) {
        Some(disk) => normalize_for_date(disk, today),
        None => (QuotaDisk::fresh(today), true),
    };
    if changed {
        let _ = write_disk(&path, &disk);
    }
    drop(guard);
    disk.to_status()
}

/// Load today's quota counter (UTC date).
pub fn load_quota(project_root: Option<&Path>) -> TtsQuotaStatus {
    load_quota_for_date(project_root, &today_utc())
}

/// Persist a quota status directly.
pub fn save_quota(project_root: Option<&Path>, status: &TtsQuotaStatus) -> Result<(), String> {
    let path = quota_path(project_root)?;
    let disk = status_to_disk(status);
    let _guard = lock_quota();
    write_disk(&path, &disk)
}

fn update_quota<F>(
    project_root: Option<&Path>,
    today: &str,
    mutate: F,
) -> Result<TtsQuotaStatus, String>
where
    F: FnOnce(&mut QuotaDisk),
{
    let path = quota_path(project_root)?;
    let _guard = lock_quota();
    let disk = read_disk(&path).unwrap_or_else(|| QuotaDisk::fresh(today));
    let (mut disk, _changed) = normalize_for_date(disk, today);
    mutate(&mut disk);
    write_disk(&path, &disk)?;
    Ok(disk.to_status())
}

/// Increment today's API request counter (and clear any previous error).
pub fn record_request(
    project_root: Option<&Path>,
    today: &str,
) -> Result<TtsQuotaStatus, String> {
    update_quota(project_root, today, |disk| {
        disk.requests_today = disk.requests_today.saturating_add(1);
        disk.last_error = None;
        disk.rate_limit_retry_after_sec = None;
    })
}

/// Increment today's cache-hit counter.
pub fn record_cache_hit(
    project_root: Option<&Path>,
    today: &str,
) -> Result<TtsQuotaStatus, String> {
    update_quota(project_root, today, |disk| {
        disk.cache_hits_today = disk.cache_hits_today.saturating_add(1);
    })
}

/// Record an API error (and optional rate-limit retry hint) in the quota file.
pub fn record_error(
    project_root: Option<&Path>,
    today: &str,
    error: &str,
    retry_after_sec: Option<u64>,
) -> Result<TtsQuotaStatus, String> {
    update_quota(project_root, today, |disk| {
        disk.last_error = Some(error.to_string());
        disk.rate_limit_retry_after_sec = retry_after_sec;
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_key_is_deterministic_and_field_sensitive() {
        let base = cache_key("gemini-3.8-flash-lite-tts", "Kore", Some("warm"), "hello");
        assert_eq!(base.len(), 64);
        assert!(base.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(
            base,
            cache_key("gemini-3.8-flash-lite-tts", "Kore", Some("warm"), "hello")
        );

        assert_ne!(
            base,
            cache_key("gemini-3.8-flash-tts", "Kore", Some("warm"), "hello")
        );
        assert_ne!(
            base,
            cache_key("gemini-3.8-flash-lite-tts", "Puck", Some("warm"), "hello")
        );
        assert_ne!(
            base,
            cache_key("gemini-3.8-flash-lite-tts", "Kore", Some("crisp"), "hello")
        );
        assert_ne!(
            base,
            cache_key("gemini-3.8-flash-lite-tts", "Kore", Some("warm"), "hello!")
        );
        assert_ne!(
            cache_key("m", "v", None, "t"),
            cache_key("m", "v", Some(""), "t")
        );
    }

    #[test]
    fn cache_store_lookup_round_trip_and_atomic_write() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let key = cache_key("gemini-3.8-flash-lite-tts", "Kore", None, "hello");
        assert!(lookup_cache(root, &key).is_none());

        let audio = vec![1u8, 2, 3, 4, 5, 6];
        let meta = CacheMetadata::new(
            key.clone(),
            "gemini-3.8-flash-lite-tts",
            "Kore",
            None,
            1.5,
            2,
        );
        let wav_path = store_cache(root, &key, &audio, &meta).unwrap();
        assert_eq!(wav_path, cache_wav_path(root, &key));
        assert!(wav_path.starts_with(cache_dir(root)));
        assert!(wav_path.is_absolute() || wav_path.starts_with(root));
        assert_eq!(
            relative_audio_path(&key),
            format!(".cache/tts/{key}.wav")
        );

        let hit = lookup_cache(root, &key).unwrap();
        assert_eq!(hit.wav_bytes, audio);
        assert_eq!(hit.metadata.unwrap().chunks_count, 2);

        // No tmp files linger after atomic writes.
        let leftovers: Vec<_> = fs::read_dir(cache_dir(root))
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn quota_persists_requests_and_cache_hits() {
        let tmp = tempfile::tempdir().unwrap();
        let root = Some(tmp.path());
        let today = "2026-12-17";

        let initial = load_quota_for_date(root, today);
        assert_eq!(initial.date, today);
        assert_eq!(initial.requests_today, 0);
        assert_eq!(initial.cache_hits_today, 0);
        assert_eq!(initial.estimated_limit, DEFAULT_ESTIMATED_LIMIT);

        record_request(root, today).unwrap();
        record_request(root, today).unwrap();
        record_cache_hit(root, today).unwrap();

        let reloaded = load_quota_for_date(root, today);
        assert_eq!(reloaded.requests_today, 2);
        assert_eq!(reloaded.cache_hits_today, 1);

        // Persisted on disk as camelCase JSON.
        let raw = fs::read_to_string(quota_path(root).unwrap()).unwrap();
        let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(value["requestsToday"], 2);
        assert_eq!(value["cacheHitsToday"], 1);
        assert_eq!(value["estimatedLimit"], 100);
    }

    #[test]
    fn quota_resets_when_date_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let root = Some(tmp.path());

        record_request(root, "2026-12-16").unwrap();
        record_cache_hit(root, "2026-12-16").unwrap();
        record_error(root, "2026-12-16", "RATE_LIMITED:60:slow down", Some(60)).unwrap();

        let stored = load_quota_for_date(root, "2026-12-16");
        assert_eq!(stored.requests_today, 1);
        assert_eq!(stored.cache_hits_today, 1);
        assert_eq!(stored.rate_limit_retry_after_sec, Some(60));

        let next_day = load_quota_for_date(root, "2026-12-17");
        assert_eq!(next_day.date, "2026-12-17");
        assert_eq!(next_day.requests_today, 0);
        assert_eq!(next_day.cache_hits_today, 0);
        assert_eq!(next_day.last_error, None);
        assert_eq!(next_day.rate_limit_retry_after_sec, None);
        assert_eq!(next_day.estimated_limit, 100);

        // Reset was persisted.
        let raw = fs::read_to_string(quota_path(root).unwrap()).unwrap();
        let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(value["date"], "2026-12-17");
        assert_eq!(value["requestsToday"], 0);
    }

    #[test]
    fn quota_records_errors_and_saves_directly() {
        let tmp = tempfile::tempdir().unwrap();
        let root = Some(tmp.path());
        let today = "2026-12-17";

        let status = record_error(root, today, "RATE_LIMITED:30:quota", Some(30)).unwrap();
        assert_eq!(status.last_error.as_deref(), Some("RATE_LIMITED:30:quota"));
        assert_eq!(status.rate_limit_retry_after_sec, Some(30));

        save_quota(
            root,
            &TtsQuotaStatus {
                date: today.to_string(),
                requests_today: 9,
                cache_hits_today: 4,
                estimated_limit: 100,
                last_error: None,
                rate_limit_retry_after_sec: None,
            },
        )
        .unwrap();
        let loaded = load_quota_for_date(root, today);
        assert_eq!(loaded.requests_today, 9);
        assert_eq!(loaded.cache_hits_today, 4);

        // record_request clears a previous error.
        record_request(root, today).unwrap();
        let loaded = load_quota_for_date(root, today);
        assert_eq!(loaded.last_error, None);
        assert_eq!(loaded.rate_limit_retry_after_sec, None);
        assert_eq!(loaded.requests_today, 10);
    }
}
