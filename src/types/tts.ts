export type TtsModelId =
  | "gemini-3.8-flash-lite-tts"
  | "gemini-3.8-flash-tts";

export const TTS_MODELS: readonly TtsModelId[] = [
  "gemini-3.8-flash-lite-tts",
  "gemini-3.8-flash-tts",
] as const;

export type TtsVoiceName =
  | "Kore"
  | "Puck"
  | "Charon"
  | "Fenrir"
  | "Aoede"
  | "Leda"
  | "Orus"
  | "Zephyr";

export const TTS_VOICES: readonly TtsVoiceName[] = [
  "Kore",
  "Puck",
  "Charon",
  "Fenrir",
  "Aoede",
  "Leda",
  "Orus",
  "Zephyr",
] as const;

export const TTS_VOCAL_TAGS: readonly string[] = [
  "<short pause>",
  "<laugh>",
  "<sigh>",
  "<gasp>",
] as const;

export interface TtsSynthesizeRequest {
  projectRoot: string;
  text: string;
  model: TtsModelId;
  voice: TtsVoiceName;
  stylePrompt?: string;
}

export interface TtsSynthesizeResponse {
  audioPath: string;
  relativePath: string;
  durationSec: number;
  waveformPeaks: number[];
  cached: boolean;
  chunksCount: number;
  model: TtsModelId;
  voice: TtsVoiceName;
}

export interface TtsQuotaStatus {
  date: string;
  requestsToday: number;
  cacheHitsToday: number;
  estimatedLimit: number;
  lastError?: string;
  rateLimitRetryAfterSec?: number;
}

export type TtsKeySource = "none" | "env" | "secrets_file";

export interface TtsApiKeyStatus {
  configured: boolean;
  source: TtsKeySource;
  maskedKey?: string;
}
