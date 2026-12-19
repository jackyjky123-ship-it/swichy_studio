//! Desktop AI coding agent bridge and interactive PTY session manager (Task 4).
//!
//! Tauri commands:
//! - `detect_ai_providers`, `pty_spawn`, `pty_write`, `pty_resize`, `pty_kill`
//! - `agent_send_prompt`, `agent_stop`
//!
//! Tauri events:
//! - `agent:pty-output` (`PtyOutputEvent`)
//! - `agent:pty-exit` (`PtyExitEvent`)
//! - `agent:chat-event` (`AgentChatEvent`)

pub mod context_builder;
pub mod dispatcher;
pub mod providers;
pub mod pty_manager;
pub mod skill;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tauri::{AppHandle, Emitter, State};

use crate::models::agent::{
    AgentPromptRequest, AiProviderId, AiProviderInfo,
};
use dispatcher::RunRegistry;
use pty_manager::{PtyManager, PtySpawnRequest};

pub const EVENT_AGENT_PTY_OUTPUT: &str = "agent:pty-output";
pub const EVENT_AGENT_PTY_EXIT: &str = "agent:pty-exit";
pub const EVENT_AGENT_CHAT_EVENT: &str = "agent:chat-event";

/// Managed state holding live PTY sessions and active agent runs.
pub struct AgentState {
    pub pty: PtyManager,
    pub runs: Arc<RunRegistry>,
}

impl Default for AgentState {
    fn default() -> Self {
        Self {
            pty: PtyManager::new(),
            runs: Arc::new(RunRegistry::new()),
        }
    }
}

impl AgentState {
    pub fn new() -> Self {
        Self::default()
    }
}

fn default_shell_program() -> String {
    #[cfg(windows)]
    {
        std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".to_string())
    }
    #[cfg(not(windows))]
    {
        if let Ok(shell) = std::env::var("SHELL") {
            let trimmed = shell.trim();
            if !trimmed.is_empty() && std::path::Path::new(trimmed).is_file() {
                return trimmed.to_string();
            }
        }
        "/bin/sh".to_string()
    }
}

#[tauri::command]
pub fn detect_ai_providers(
    custom_paths: Option<HashMap<String, String>>,
) -> Result<Vec<AiProviderInfo>, String> {
    Ok(providers::detect_providers(custom_paths.as_ref()))
}

#[tauri::command]
pub fn pty_spawn(
    app: AppHandle,
    state: State<'_, AgentState>,
    session_id: String,
    cwd: String,
    provider_id: Option<AiProviderId>,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    let cwd_path = PathBuf::from(cwd.trim());
    if !cwd_path.is_dir() {
        return Err(format!(
            "PTY working directory does not exist: {}",
            cwd_path.display()
        ));
    }

    let (program, args) = match provider_id {
        Some(id) => {
            let binary = providers::resolve_binary(id, None)?;
            (
                binary.to_string_lossy().into_owned(),
                providers::build_interactive_args(id),
            )
        }
        None => (default_shell_program(), Vec::new()),
    };

    let output_app = app.clone();
    let exit_app = app;
    state.pty.spawn(
        PtySpawnRequest {
            session_id,
            cwd: cwd_path,
            program,
            args,
            cols,
            rows,
        },
        move |event| {
            let _ = output_app.emit(EVENT_AGENT_PTY_OUTPUT, event);
        },
        move |event| {
            let _ = exit_app.emit(EVENT_AGENT_PTY_EXIT, event);
        },
    )
}

#[tauri::command]
pub fn pty_write(state: State<'_, AgentState>, session_id: String, data: String) -> Result<(), String> {
    state.pty.write(&session_id, &data)
}

#[tauri::command]
pub fn pty_resize(
    state: State<'_, AgentState>,
    session_id: String,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    state.pty.resize(&session_id, cols, rows)
}

#[tauri::command]
pub fn pty_kill(state: State<'_, AgentState>, session_id: String) -> Result<(), String> {
    state.pty.kill(&session_id)
}

#[tauri::command]
pub fn agent_send_prompt(
    app: AppHandle,
    state: State<'_, AgentState>,
    request: AgentPromptRequest,
) -> Result<String, String> {
    let chat_app = app;
    dispatcher::spawn_agent_run(request, &state.runs, move |event| {
        let _ = chat_app.emit(EVENT_AGENT_CHAT_EVENT, event);
    })
}

#[tauri::command]
pub fn agent_stop(state: State<'_, AgentState>, run_id: String) -> Result<(), String> {
    state.runs.stop(&run_id);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_state_default_is_empty() {
        let state = AgentState::default();
        assert_eq!(state.pty.session_count(), 0);
        assert_eq!(state.runs.active_count(), 0);
    }

    #[test]
    fn default_shell_program_is_non_empty() {
        assert!(!default_shell_program().is_empty());
    }
}
