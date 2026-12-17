use serde::{Deserialize, Serialize};

use super::project::{ProjectManifest, ReferenceVideoInfo};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiProviderId {
    Claude,
    Codex,
    Agy,
    OpenCode,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiProviderInfo {
    pub id: AiProviderId,
    pub display_name: String,
    pub binary_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_path: Option<String>,
    pub available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authenticated: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auth_hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentPromptRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
    pub provider_id: AiProviderId,
    pub project_root: String,
    pub prompt: String,
    pub manifest: ProjectManifest,
    pub playhead_time: f64,
    #[serde(default)]
    pub selected_clip_ids: Vec<String>,
    pub include_playhead_context: bool,
    pub include_selected_clip_context: bool,
    pub include_templates_context: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_video: Option<ReferenceVideoInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_binary_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pty_session_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentChatEventKind {
    Started,
    Delta,
    ToolUse,
    FileChanged,
    Completed,
    Error,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentChatEvent {
    pub run_id: String,
    pub provider_id: AiProviderId,
    pub kind: AgentChatEventKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    pub timestamp: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PtyOutputEvent {
    pub session_id: String,
    pub data: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PtyExitEvent {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signal: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_provider_id_serializes_lowercase() {
        assert_eq!(
            serde_json::to_string(&AiProviderId::Claude).unwrap(),
            "\"claude\""
        );
        assert_eq!(
            serde_json::to_string(&AiProviderId::Codex).unwrap(),
            "\"codex\""
        );
        assert_eq!(
            serde_json::to_string(&AiProviderId::Agy).unwrap(),
            "\"agy\""
        );
        assert_eq!(
            serde_json::to_string(&AiProviderId::OpenCode).unwrap(),
            "\"opencode\""
        );
    }

    #[test]
    fn agent_events_round_trip() {
        let chat_event = AgentChatEvent {
            run_id: "run-1".to_string(),
            provider_id: AiProviderId::OpenCode,
            kind: AgentChatEventKind::FileChanged,
            text: Some("Updated lower third".to_string()),
            tool_name: Some("write_file".to_string()),
            file_path: Some("motion/lower_third.ts".to_string()),
            timestamp: "2026-12-14T00:00:00Z".to_string(),
        };

        let val = serde_json::to_value(&chat_event).unwrap();
        assert_eq!(val["runId"], "run-1");
        assert_eq!(val["providerId"], "opencode");
        assert_eq!(val["kind"], "file_changed");
        assert_eq!(val["filePath"], "motion/lower_third.ts");

        let parsed: AgentChatEvent = serde_json::from_value(val).unwrap();
        assert_eq!(chat_event, parsed);

        let pty_out = PtyOutputEvent {
            session_id: "pty-1".to_string(),
            data: "\x1b[32mready\x1b[0m\n".to_string(),
        };
        let pty_json = serde_json::to_string(&pty_out).unwrap();
        assert_eq!(
            serde_json::from_str::<PtyOutputEvent>(&pty_json).unwrap(),
            pty_out
        );
    }
}
