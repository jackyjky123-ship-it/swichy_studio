//! Multi-track FFmpeg video export (Task 3).
//!
//! Tauri command: `export_video`
//! Tauri event: `export:progress` (`ExportProgress`)

pub mod ffmpeg;

use crate::media::MediaError;
use crate::models::project::{ExportProgress, ExportRequest};
use tauri::{AppHandle, Emitter};
use thiserror::Error;

/// Event name emitted with [`ExportProgress`] payloads during export.
pub const EVENT_EXPORT_PROGRESS: &str = "export:progress";

#[derive(Debug, Error)]
pub enum ExportError {
    #[error("required binary not found on PATH: {0}")]
    ToolMissing(&'static str),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid export request: {0}")]
    InvalidRequest(String),
    #[error("ffmpeg export failed: {0}")]
    Ffmpeg(String),
    #[error("media error: {0}")]
    Media(#[from] MediaError),
}

/// Tauri command `export_video`.
///
/// Builds the FFmpeg multi-track export command, runs it, and emits
/// `export:progress` events to the frontend. Returns the output `.mp4` path.
#[tauri::command]
pub async fn export_video(app: AppHandle, request: ExportRequest) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let emitter = app.clone();
        ffmpeg::export_video_blocking(&request, move |progress: ExportProgress| {
            let _ = emitter.emit(EVENT_EXPORT_PROGRESS, progress);
        })
        .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_event_name_matches_ipc_contract() {
        assert_eq!(EVENT_EXPORT_PROGRESS, "export:progress");
    }
}
