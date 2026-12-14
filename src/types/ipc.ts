import type {
  AgentChatEvent,
  PtyExitEvent,
  PtyOutputEvent,
} from "./agent";
import type {
  ExportProgress,
  MotionFileEntry,
  ProjectManifest,
} from "./project";

export const IPC_COMMANDS = {
  CREATE_PROJECT: "create_project",
  OPEN_PROJECT: "open_project",
  SAVE_PROJECT: "save_project",
  READ_MOTION_FILES: "read_motion_files",
  WRITE_MOTION_FILE: "write_motion_file",
  IMPORT_MEDIA: "import_media",
  EXTRACT_REFERENCE_VIDEO: "extract_reference_video",
  EXPORT_VIDEO: "export_video",
  DETECT_AI_PROVIDERS: "detect_ai_providers",
  PTY_SPAWN: "pty_spawn",
  PTY_WRITE: "pty_write",
  PTY_RESIZE: "pty_resize",
  PTY_KILL: "pty_kill",
  AGENT_SEND_PROMPT: "agent_send_prompt",
  AGENT_STOP: "agent_stop",
  TTS_SYNTHESIZE: "tts_synthesize",
  TTS_GET_QUOTA: "tts_get_quota",
  TTS_SAVE_API_KEY: "tts_save_api_key",
  TTS_GET_API_KEY_STATUS: "tts_get_api_key_status",
} as const;

export type IpcCommandName =
  (typeof IPC_COMMANDS)[keyof typeof IPC_COMMANDS];

export const IPC_EVENTS = {
  PROJECT_EXTERNAL_UPDATE: "project:external-update",
  MOTION_FILE_CHANGED: "motion:file-changed",
  EXPORT_PROGRESS: "export:progress",
  AGENT_PTY_OUTPUT: "agent:pty-output",
  AGENT_PTY_EXIT: "agent:pty-exit",
  AGENT_CHAT_EVENT: "agent:chat-event",
} as const;

export type IpcEventName = (typeof IPC_EVENTS)[keyof typeof IPC_EVENTS];

export interface IpcEventPayloads {
  [IPC_EVENTS.PROJECT_EXTERNAL_UPDATE]: ProjectManifest;
  [IPC_EVENTS.MOTION_FILE_CHANGED]: MotionFileEntry;
  [IPC_EVENTS.EXPORT_PROGRESS]: ExportProgress;
  [IPC_EVENTS.AGENT_PTY_OUTPUT]: PtyOutputEvent;
  [IPC_EVENTS.AGENT_PTY_EXIT]: PtyExitEvent;
  [IPC_EVENTS.AGENT_CHAT_EVENT]: AgentChatEvent;
}
