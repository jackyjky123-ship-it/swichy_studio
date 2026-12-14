export type TrackKind = "motion_gfx" | "b_cut" | "a_cut" | "voice";

export const TRACK_KIND_ORDER: readonly TrackKind[] = [
  "motion_gfx",
  "b_cut",
  "a_cut",
  "voice",
] as const;

export type ToolMode = "select" | "split";

export type EasingType =
  | "linear"
  | "easeIn"
  | "easeOut"
  | "easeInOut"
  | "spring";

export const EASING_TYPES: readonly EasingType[] = [
  "linear",
  "easeIn",
  "easeOut",
  "easeInOut",
  "spring",
] as const;

export type KeyframableProperty =
  | "x"
  | "y"
  | "scale"
  | "rotation"
  | "opacity"
  | "volume"
  | `prop.${string}`;

export type PropValue = string | number | boolean;

export type PropFieldType = "text" | "color" | "number" | "boolean" | "select";

export interface Keyframe {
  id: string;
  time: number;
  value: number;
  easing: EasingType;
}

export interface ClipTransform {
  x: number;
  y: number;
  scale: number;
  rotation: number;
  opacity: number;
}

export const DEFAULT_CLIP_TRANSFORM: ClipTransform = {
  x: 0,
  y: 0,
  scale: 1,
  rotation: 0,
  opacity: 1,
};

export interface PropSchemaField {
  key: string;
  label: string;
  type: PropFieldType;
  defaultValue: PropValue;
  min?: number;
  max?: number;
  step?: number;
  options?: string[];
  keyframable?: boolean;
}

export interface TemplateMeta {
  id: string;
  name: string;
  description: string;
  category?: string;
  defaultDuration: number;
  modulePath?: string;
  source?: string;
  propSchema: PropSchemaField[];
  tags?: string[];
}

export interface Clip {
  id: string;
  trackId: string;
  kind: TrackKind;
  name: string;
  timelineStart: number;
  duration: number;
  sourcePath?: string;
  sourceIn: number;
  sourceDuration?: number;
  motionModule?: string;
  props?: Record<string, PropValue>;
  transform: ClipTransform;
  volume: number;
  muted?: boolean;
  fadeIn?: number;
  fadeOut?: number;
  waveformPeaks?: number[];
  keyframes?: Partial<Record<KeyframableProperty, Keyframe[]>>;
  color?: string;
  notes?: string;
}

export interface Track {
  id: string;
  kind: TrackKind;
  name: string;
  muted: boolean;
  hidden: boolean;
  locked: boolean;
  order: number;
}

export interface ProjectManifest {
  version: string;
  id: string;
  name: string;
  rootDir: string;
  width: number;
  height: number;
  fps: number;
  tracks: Track[];
  clips: Clip[];
  templates: TemplateMeta[];
  createdAt: string;
  updatedAt: string;
}

export interface MotionFileEntry {
  relativePath: string;
  content: string;
  updatedAt?: string;
}

export interface MediaMetadata {
  assetPath: string;
  relativePath: string;
  fileName: string;
  kind: TrackKind;
  duration: number;
  width?: number;
  height?: number;
  fps?: number;
  videoCodec?: string;
  audioCodec?: string;
  hasAudio: boolean;
  hasVideo: boolean;
  waveformPeaks?: number[];
}

export interface ReferenceVideoInfo {
  id: string;
  sourcePath: string;
  fileName: string;
  duration: number;
  width: number;
  height: number;
  fps: number;
  framePaths: string[];
}

export interface ExportRequest {
  projectRoot: string;
  manifest: ProjectManifest;
  outputPath: string;
  overlayDir?: string;
  includeMotionOverlays: boolean;
  crf?: number;
}

export type ExportStatus = "preparing" | "encoding" | "completed" | "failed";

export interface ExportProgress {
  percent: number;
  currentTimeSec: number;
  totalDurationSec: number;
  status: ExportStatus;
  message?: string;
  outputPath?: string;
}
