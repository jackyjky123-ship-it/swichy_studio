import type { ProjectManifest, ReferenceVideoInfo } from "./project";

export type AiProviderId = "claude" | "codex" | "agy" | "opencode";

export const AI_PROVIDER_IDS: readonly AiProviderId[] = [
  "claude",
  "codex",
  "agy",
  "opencode",
] as const;

export interface AiProviderInfo {
  id: AiProviderId;
  displayName: string;
  binaryName: string;
  resolvedPath?: string;
  available: boolean;
  version?: string;
  installHint?: string;
  authenticated?: boolean;
  authHint?: string;
}

export interface AgentPromptRequest {
  runId?: string;
  providerId: AiProviderId;
  projectRoot: string;
  prompt: string;
  manifest: ProjectManifest;
  playheadTime: number;
  selectedClipIds: string[];
  includePlayheadContext: boolean;
  includeSelectedClipContext: boolean;
  includeTemplatesContext: boolean;
  referenceVideo?: ReferenceVideoInfo;
  customBinaryPath?: string;
  ptySessionId?: string;
}

export type AgentChatEventKind =
  | "started"
  | "delta"
  | "tool_use"
  | "file_changed"
  | "completed"
  | "error"
  | "stopped";

export interface AgentChatEvent {
  runId: string;
  providerId: AiProviderId;
  kind: AgentChatEventKind;
  text?: string;
  toolName?: string;
  filePath?: string;
  timestamp: string;
}

export interface PtyOutputEvent {
  sessionId: string;
  data: string;
}

export interface PtyExitEvent {
  sessionId: string;
  exitCode?: number;
  signal?: string;
}

export interface AgentToolActivity {
  toolName: string;
  filePath?: string;
  summary?: string;
}

export interface AgentChatMessage {
  id: string;
  runId?: string;
  role: "user" | "assistant" | "system";
  providerId?: AiProviderId;
  content: string;
  toolActivities?: AgentToolActivity[];
  referenceVideo?: ReferenceVideoInfo;
  status?: "streaming" | "completed" | "error" | "stopped";
  timestamp: string;
}
