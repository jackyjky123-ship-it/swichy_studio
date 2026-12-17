import {
  DEFAULT_CLIP_TRANSFORM,
  TRACK_KIND_ORDER,
  type Clip,
  type MotionFileEntry,
  type ProjectManifest,
  type PropValue,
  type TemplateMeta,
  type Track,
  type TrackKind,
} from "../types/project";
import {
  BUILTIN_TEMPLATES,
  getBuiltinTemplate,
  getTemplateDefaultProps,
  type BuiltinTemplate,
} from "./builtinTemplates";

export const DEMO_PROJECT_ID = "proj_cutcode_demo";
export const DEMO_PROJECT_ROOT = "cutcode-studio-demo";
export const DEMO_PROJECT_TIMESTAMP = "2026-12-14T00:00:00Z";

const TRACK_DEFS: ReadonlyArray<{
  id: string;
  kind: TrackKind;
  name: string;
}> = [
  { id: "track-motion", kind: "motion_gfx", name: "Motion GFX" },
  { id: "track-bcut", kind: "b_cut", name: "B-Cut" },
  { id: "track-acut", kind: "a_cut", name: "A-Cut" },
  { id: "track-voice", kind: "voice", name: "Voice" },
];

function demoPeaks(): number[] {
  return Array.from({ length: 200 }, (_, index) => {
    const envelope =
      0.18 +
      0.38 * Math.abs(Math.sin(index * 0.13)) +
      0.28 * Math.abs(Math.sin(index * 0.31 + 0.7));
    return Number(Math.min(1, envelope).toFixed(3));
  });
}

function templateMeta(template: BuiltinTemplate): TemplateMeta {
  return {
    id: template.id,
    name: template.name,
    description: template.description,
    category: template.category,
    defaultDuration: template.defaultDuration,
    modulePath: template.modulePath,
    source: template.source,
    propSchema: template.propSchema,
    tags: template.tags,
  };
}

function makeClip(
  overrides: Omit<Clip, "transform" | "sourceIn" | "volume"> &
    Partial<Pick<Clip, "transform" | "sourceIn" | "volume">>,
): Clip {
  return {
    transform: DEFAULT_CLIP_TRANSFORM,
    sourceIn: 0,
    volume: 1,
    ...overrides,
  };
}

function motionClip(
  id: string,
  templateId: string,
  timelineStart: number,
  duration: number,
  name: string,
  propOverrides: Record<string, PropValue> = {},
  notes?: string,
): Clip {
  const template = getBuiltinTemplate(templateId);
  const defaults = template
    ? getTemplateDefaultProps(template)
    : ({} as Record<string, PropValue>);
  const clip = makeClip({
    id,
    trackId: "track-motion",
    kind: "motion_gfx",
    name,
    timelineStart,
    duration,
    motionModule: template?.modulePath ?? `motion/${templateId}.ts`,
    props: { ...defaults, ...propOverrides },
    color: "#38BDF8",
    notes,
  });

  if (templateId === "kinetic-lower-third") {
    clip.keyframes = {
      opacity: [
        { id: `${id}-kf-opacity-in`, time: 0, value: 0, easing: "easeOut" },
        { id: `${id}-kf-opacity-full`, time: 0.35, value: 1, easing: "easeOut" },
        { id: `${id}-kf-opacity-out`, time: duration - 0.4, value: 1, easing: "easeIn" },
        { id: `${id}-kf-opacity-end`, time: duration, value: 0, easing: "easeIn" },
      ],
      x: [
        { id: `${id}-kf-x-in`, time: 0, value: -120, easing: "spring" },
        { id: `${id}-kf-x-rest`, time: 0.5, value: 0, easing: "spring" },
      ],
    };
  } else if (templateId === "metric-counter") {
    clip.keyframes = {
      scale: [
        { id: `${id}-kf-scale-in`, time: 0, value: 0.72, easing: "easeOut" },
        { id: `${id}-kf-scale-rest`, time: 0.45, value: 1, easing: "easeOut" },
      ],
    };
  }

  return clip;
}

/**
 * Instant interactive demo project used on first launch and in browser preview.
 * Deterministic ids and timestamps keep tests stable.
 */
export function createDemoManifest(
  name = "CutCode Studio Demo",
  rootDir = DEMO_PROJECT_ROOT,
): ProjectManifest {
  const tracks: Track[] = TRACK_DEFS.map((def, order) => ({
    id: def.id,
    kind: def.kind,
    name: def.name,
    muted: false,
    hidden: false,
    locked: false,
    order,
  }));

  const clips: Clip[] = [
    motionClip(
      "clip-demo-lower-third",
      "kinetic-lower-third",
      0.5,
      4,
      "Lower Third — CutCode Studio",
      {
        title: "CutCode Studio",
        subtitle: "Prompt-to-edit video workflow",
        accentColor: "#38BDF8",
      },
      "Demo motion graphics clip; edit props in the inspector.",
    ),
    motionClip(
      "clip-demo-metric",
      "metric-counter",
      5.2,
      3.2,
      "KPI Counter — Edits Automated",
      {
        label: "Edits Automated",
        targetValue: 128,
        suffix: "",
        trend: "+42% this week",
        accentColor: "#38BDF8",
      },
    ),
    motionClip(
      "clip-demo-title",
      "title-reveal",
      9.2,
      2.6,
      "Title Reveal — Ship Faster",
      {
        title: "Ship Faster",
        subtitle: "From prompt to final cut",
        accentColor: "#38BDF8",
      },
    ),
    makeClip({
      id: "clip-demo-broll-1",
      trackId: "track-bcut",
      kind: "b_cut",
      name: "Studio Wide",
      timelineStart: 0,
      duration: 4,
      sourcePath: "assets/b-cut/studio-wide.mp4",
      sourceIn: 0,
      sourceDuration: 8,
      color: "#FB923C",
    }),
    makeClip({
      id: "clip-demo-broll-2",
      trackId: "track-bcut",
      kind: "b_cut",
      name: "Screen Capture",
      timelineStart: 5,
      duration: 4,
      sourcePath: "assets/b-cut/screen-capture.mp4",
      sourceIn: 1,
      sourceDuration: 12,
      color: "#FB923C",
    }),
    makeClip({
      id: "clip-demo-acut-1",
      trackId: "track-acut",
      kind: "a_cut",
      name: "Host A-Roll",
      timelineStart: 0,
      duration: 5,
      sourcePath: "assets/a-cut/host-a-roll.mp4",
      sourceIn: 0,
      sourceDuration: 5,
      volume: 1,
      color: "#34D399",
    }),
    makeClip({
      id: "clip-demo-acut-2",
      trackId: "track-acut",
      kind: "a_cut",
      name: "Host A-Roll B",
      timelineStart: 5,
      duration: 7,
      sourcePath: "assets/a-cut/host-a-roll-b.mp4",
      sourceIn: 0.5,
      sourceDuration: 7,
      volume: 0.9,
      color: "#34D399",
    }),
    makeClip({
      id: "clip-demo-voice",
      trackId: "track-voice",
      kind: "voice",
      name: "Demo Voiceover",
      timelineStart: 0.4,
      duration: 11,
      sourcePath: "assets/voice/demo-voiceover.wav",
      sourceIn: 0,
      sourceDuration: 11,
      volume: 1,
      waveformPeaks: demoPeaks(),
      color: "#A78BFA",
      notes: "Demo narration with Gemini 3.8 TTS (pre-baked waveform).",
    }),
  ];

  return {
    version: "1.0.0",
    id: DEMO_PROJECT_ID,
    name,
    rootDir,
    width: 1920,
    height: 1080,
    fps: 30,
    tracks,
    clips,
    templates: BUILTIN_TEMPLATES.map(templateMeta),
    createdAt: DEMO_PROJECT_TIMESTAMP,
    updatedAt: DEMO_PROJECT_TIMESTAMP,
  };
}

/** Demo motion modules backed by the built-in templates. */
export function createDemoMotionFiles(): MotionFileEntry[] {
  return BUILTIN_TEMPLATES.map((template) => ({
    relativePath: template.modulePath,
    content: template.source,
    updatedAt: DEMO_PROJECT_TIMESTAMP,
  }));
}

/** Map of `motion/<id>.ts` -> TypeScript source for every built-in template. */
export function getBuiltinMotionSources(): Record<string, string> {
  const sources: Record<string, string> = {};
  for (const template of BUILTIN_TEMPLATES) {
    sources[template.modulePath] = template.source;
  }
  return sources;
}

export function isDemoManifest(manifest: ProjectManifest | null | undefined): boolean {
  return Boolean(manifest && (manifest.id === DEMO_PROJECT_ID || manifest.rootDir === DEMO_PROJECT_ROOT));
}

export const DEMO_TRACK_ORDER = TRACK_KIND_ORDER;
