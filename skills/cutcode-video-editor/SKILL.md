---
name: cutcode-video-editor
description: Edit video footage, timeline keyframes, audio, and Canvas2D motion graphics in a CutCode Studio project (project.json + motion/*.ts). Use when asked to cut, trim, arrange, pace, caption, title, animate, add lower thirds/callouts, match a reference video, or otherwise modify a CutCode Studio edit.
version: 1.0.0
---

# CutCode Studio — Video Editing & Motion Skill

You are editing a **CutCode Studio** project: a folder that is a live,
code-driven non-linear editor. The desktop studio watches the folder and
updates the preview while you work.

The two source-of-truth artifacts are:

- `project.json` — the timeline manifest (tracks, clips, transforms, keyframes, audio, template metadata).
- `motion/*.ts` — self-contained Canvas2D motion-graphics modules referenced by `motion_gfx` clips.

**Act on the files, don't just explain edits.** Read the timeline context,
make the smallest correct file edits, and report what changed.

## Read the right reference before editing

This file is injected into every CutCode Studio agent run. Detailed recipes live
next to it in `.ai-editor/skills/cutcode-video-editor/references/`:

| Task | Reference |
| :--- | :--- |
| Cut / trim / split / ripple / layer footage, B-roll, audio, captions, transitions | `references/footage-editing.md` |
| Write or modify Canvas2D motion graphics (`motion/*.ts`) | `references/motion-graphics.md` |
| Animate transforms, props, or volume with keyframes | `references/keyframes.md` |
| Reuse built-in templates, create template metadata, export behavior | `references/templates-and-export.md` |
| Diagnose errors, validation checklist, limits and pitfalls | `references/troubleshooting.md` |

Read the relevant reference file(s) before making a non-trivial edit.

## Operating rules (always apply)

1. **Inspect first.** Read `.ai-editor/CONTEXT.md` (timeline snapshot + selected
   clip details + templates + reference storyboard), `project.json`, and the
   motion module(s) you will touch. Preserve unrelated edits and existing ids.
2. **Use exact camelCase JSON and exact wire values.** A typo in a key or enum
   silently disappears or breaks validation.
3. **Edit safely.** Write `project.json` to a temporary sibling and rename it
   over the original (atomic write) so the studio never reads half a file.
   Motion modules can be written directly.
4. **Keep both processes valid.** Every `project.json` edit must be valid JSON
   and match the schema below. Every `motion/*.ts` edit must still compile and
   export `render`.
5. **Times are seconds, clip-local keyframes start at 0.** `timelineStart` is on
   the project timeline; keyframe `time` and motion `state.time` are seconds
   since the clip started.
6. **Stay deterministic.** Motion frames must be a pure function of `state`;
   never use `Math.random()`, `Date.now()`, timers, or navigation. The studio
   renders arbitrary frames for export.
7. **Respect real capabilities.** See "Capabilities & limits" below before
   promising an exported effect.

## Project layout

```text
project.json                     Timeline manifest (canonical source of truth)
motion/<name>.ts                 Canvas2D motion modules, one per template/clip
templates/                       Optional reusable template assets
assets/a-cut/                    Primary camera / A-roll footage
assets/b-cut/                    B-roll / cutaway footage
assets/voice/                    Voice-over / TTS audio
assets/refs/                     Reference videos for inspiration
.ai-editor/CONTEXT.md            Per-run timeline snapshot and instructions
.ai-editor/AGENT_GUIDE.md        Project editing guide
.ai-editor/skills/               Agent skill files (this skill)
.ai-editor/reference_frames/     8 storyboard JPEGs from attached reference video
```

## `project.json` quick schema

```json
{
  "version": "1.0.0",
  "id": "proj_...",
  "name": "My Video",
  "rootDir": "/absolute/path/to/project",
  "width": 1920,
  "height": 1080,
  "fps": 30,
  "tracks": [
    { "id": "track-motion", "kind": "motion_gfx", "name": "Motion GFX", "muted": false, "hidden": false, "locked": false, "order": 0 },
    { "id": "track-bcut",   "kind": "b_cut",      "name": "B-Cut",      "muted": false, "hidden": false, "locked": false, "order": 1 },
    { "id": "track-acut",   "kind": "a_cut",      "name": "A-Cut",      "muted": false, "hidden": false, "locked": false, "order": 2 },
    { "id": "track-voice",  "kind": "voice",      "name": "Voice",      "muted": false, "hidden": false, "locked": false, "order": 3 }
  ],
  "clips": [
    {
      "id": "clip-intro",
      "trackId": "track-acut",
      "kind": "a_cut",
      "name": "Intro A-Roll",
      "timelineStart": 0,
      "duration": 5,
      "sourcePath": "assets/a-cut/intro.mp4",
      "sourceIn": 1.5,
      "sourceDuration": 12,
      "volume": 1,
      "muted": false,
      "fadeIn": 0.2,
      "fadeOut": 0.3,
      "transform": { "x": 0, "y": 0, "scale": 1, "rotation": 0, "opacity": 1 },
      "keyframes": {
        "opacity": [
          { "id": "kf-in", "time": 0, "value": 0, "easing": "easeOut" },
          { "id": "kf-on", "time": 0.4, "value": 1, "easing": "easeOut" }
        ]
      },
      "color": "#34D399",
      "notes": "optional"
    }
  ],
  "templates": [],
  "createdAt": "...",
  "updatedAt": "..."
}
```

Hard schema rules:

- `track.kind` and `clip.kind` are one of `"motion_gfx"`, `"b_cut"`, `"a_cut"`, `"voice"`.
- Every `clip.trackId` must reference an existing track id; ids are unique.
- `timelineStart >= 0`, `duration > 0` (practical minimum 0.05s), `fps > 0`.
- `rootDir` must stay pointing at the project folder.
- Clip fields are camelCase: `trackId`, `timelineStart`, `sourcePath`, `sourceIn`,
  `sourceDuration`, `motionModule`, `fadeIn`, `fadeOut`, `waveformPeaks`,
  `keyframes`, `propSchema`, `defaultDuration`, `modulePath`, `defaultValue`.
- `motion_gfx` clips point at a module with `motionModule` (e.g.
  `"motion/my-title.ts"`) and store template values in `props`.
- Do not invent extra clip properties for effects the editor does not have
  (there is no `crop`, `speed`, `filter`, or `transition` field).

## Footage editing essentials

- **Tracks:** `a_cut` is primary footage, `b_cut` is B-roll layered on top of
  A-cut, `voice` is audio-only, `motion_gfx` is the transparent Canvas2D
  overlay drawn above all footage.
- **Trim start:** `timelineStart += delta`, `duration -= delta`,
  `sourceIn += delta` (for media clips). Trim end: change `duration` and keep
  `sourceIn`; clamp to `sourceDuration - sourceIn` when `sourceDuration` is set.
- **Split at timeline time T:** left clip keeps id and `duration = T - start`;
  right clip gets a new unique id, `timelineStart = T`,
  `duration = oldDuration - offset`, and for media clips
  `sourceIn = oldSourceIn + offset`. Partition clip-local keyframes and shift
  right-half times by `-offset`; split `motion_gfx` clips restart local time.
- **Move:** change `timelineStart` only. Keyframes do not move.
- **Delete:** remove the clip; if the user said "ripple delete" / "close the
  gap", shift later clips on that track earlier by the removed duration.
- **A/B layering:** B-cut draws on top of A-cut. For a preview portrait/crossfade,
  overlap the two clips' timeline ranges and keyframe their `opacity`
  down/up (preview-only — see capabilities below).
- **Footage transform:** `x`/`y` are pixel offsets from frame center (positive
  right/down), `scale` is a multiplier (`1` = full frame, `.35` = picture-in-
  picture), `rotation` is degrees clockwise around center, `opacity` is 0..1.
- **Audio:** use `volume` (0..1), `muted`, `fadeIn`, `fadeOut` on media and
  voice clips. For dialogue/VO on top of music, lower the music clip's
  `volume` or split it around speech and add `fadeIn`/`fadeOut`.
- **Cuts should be motivated:** tighten dead air, put B-roll over spoken
  sections, keep A-cut and Voice mentally synchronized.

See `references/footage-editing.md` for complete cut/split/transition/caption
recipes and JSON examples.

## Motion graphics essentials

Every `motion_gfx` clip points at a TypeScript module that draws one frame in
the project coordinate space (`0..width`, `0..height`):

```ts
type Props = Record<string, string | number | boolean>;

export function render(
  ctx: CanvasRenderingContext2D,
  state: {
    width: number;
    height: number;
    time: number;       // seconds since the clip started
    duration: number;   // clip duration in seconds
    progress: number;   // clamped 0..1 across the clip
    props: Props;       // clip.props with keyframed prop values resolved
  }
): void {
  const w = Number(state.width) || 1920;
  const h = Number(state.height) || 1080;
  const u = Math.min(w / 1920, h / 1080);
  const p = Math.max(0, Math.min(1, Number(state.progress) || 0));
  const title = typeof state.props.title === "string" ? state.props.title : "Title";

  ctx.save();
  // ... deterministic Canvas2D drawing based on p / state.time ...
  ctx.restore();
}
```

Rules:

- Must be a **named `render` export** (`export function render(ctx, state) { ... }`).
  A missing export or thrown error shows a red `MOTION ERROR` badge in preview
  instead of crashing.
- Modules are transpiled with Sucrase: **no imports**, no `require`, no React,
  no DOM/HTML, no async work, no external libraries. Only standard Canvas2D
  methods and plain JavaScript/TypeScript.
- The runner already saves/restores and applies the clip's transform (including
  keyframed transform/opacity) before calling `render`. Draw in the full
  `width x height` space, not in a pre-transformed corner.
- Drive animation from `state.progress` for scenes that should fill the clip,
  or from `state.time` (seconds) for fixed-speed loops. Clamp with
  `Math.min`/`Math.max`; use an ease helper.
- Use `ctx.measureText` + manual word wrapping for text; prefer fonts
  `"Inter", system-ui, sans-serif`. Keep key text inside safe areas:
  at 1920×1080 keep important text ≥ 80px from left/right edges and ≥ 100px from
  top/bottom; main headlines ~84px+, supporting text ~44px+.
- Always restore `ctx` state (`save()` / `restore()`) and avoid leaking
  `globalAlpha`, `shadowBlur`, `textAlign`, `lineDash`, or clip regions.
- Read `state.props` with safe fallbacks so the template never renders
  `"undefined"` when a prop is missing.

See `references/motion-graphics.md` for easing/spring helpers, safe text
wrapping, lower thirds, counters, callouts, captions, wipes, and visual effects.

## Keyframes essentials

Keyframes live under `clip.keyframes` keyed by property:

- Built-in transform: `"x"`, `"y"`, `"scale"`, `"rotation"`, `"opacity"`.
- Built-in audio: `"volume"`.
- Template props: `"prop.<key>"` (numeric only; resolves into `state.props[key]`).

Each property maps to an array sorted by `time` (clip-local seconds):

```json
"keyframes": {
  "opacity": [
    { "id": "kf-1", "time": 0,    "value": 0, "easing": "easeOut" },
    { "id": "kf-2", "time": 0.35, "value": 1, "easing": "easeOut" },
    { "id": "kf-3", "time": 3.6,  "value": 1, "easing": "easeIn" },
    { "id": "kf-4", "time": 4.0,  "value": 0, "easing": "easeIn" }
  ],
  "prop.targetValue": [
    { "id": "kf-5", "time": 0,   "value": 0,   "easing": "easeOut" },
    { "id": "kf-6", "time": 1.2, "value": 128, "easing": "easeOut" }
  ]
}
```

- `easing` is one of `"linear"`, `"easeIn"`, `"easeOut"`, `"easeInOut"`,
  `"spring"`. The easing on a keyframe controls the segment **starting** at it.
- Values are held before the first and after the last keyframe. With 2–3
  keyframes, use `spring` only for entrances with a little overshoot; use
  `easeOut`/`easeInOut` for smooth opacity/position.
- Keyframe tracks override the static `transform`/`volume`/`props` value
  while present.
- Old keyframes are clip-local; when you split or trim a clip manually, shift
  or clamp keyframe times so the animation stays aligned.

See `references/keyframes.md` for timing patterns and split/trim formulas.

## Reference video workflow

When `.ai-editor/CONTEXT.md` includes a `## Reference Video` section, the
storyboard frames listed under it were extracted at 8 evenly spaced midpoints
(`.ai-editor/reference_frames/*.jpg`). Use them to infer:

- pacing / cut rhythm (shot length, hard cuts vs dissolves, energy),
- composition / framing / text placement / color mood,
- motion vocabulary (kinetic type, slide-ins, zooms, wipes, emphasis beats).

Then reproduce the **style** with the project's real schema — timing on the
timeline, motion in `motion/*.ts` — rather than copying watermarks, faces, or
brand assets. Keep the user's existing footage and ids unless asked to replace
them.

## Capabilities & limits (be accurate)

- **Exported MP4** goes through FFmpeg in the Rust backend:
  - A-cut/B-cut footage is trimmed by `sourceIn` + `duration` at
    `timelineStart`, scaled/padded to project size, A-cut below B-cut,
    followed by the rendered `motion_gfx` transparent PNG overlay sequence.
  - Audio uses static `clip.volume`, `fadeIn`, `fadeOut`, `muted`, and track
    mute state.
  - **Preview-only today:** A/B clip transforms (`x/y/scale/rotation/opacity`),
    A/B keyframes (including opacity crossfades) and `volume` keyframes animate
    the live preview, while the current FFmpeg export ignores them for A/B
    footage and audio. `motion_gfx` transforms/keyframes ARE exported (the
    overlay PNG pass renders them). To get an exported transition, place a
    short `motion_gfx` wipe/flash/mask clip over the cut; to get exported audio
    changes use static `volume` + `fadeIn`/`fadeOut`. Do not promise an exported
    camera move/keyframed B-roll zoom or crossfade from A/B fields alone.
- **No imports/assets in motion modules** — modules are pure Canvas2D code.
  They cannot `fetch`, load images, or use external packages.
- **No playback rate, crop, arbitrary FFmpeg filters, nested sequences, or
  timeline transitions fields.** For preview transitions overlap clips +
  keyframe opacity; for exported transitions use a `motion_gfx` overlay.
- **No export command needed** unless the user explicitly asks for an MP4;
  the studio's Export button handles preview overlay rendering + FFmpeg.

## Workflow

1. **Classify the request:** timeline/footage edit, motion-graphics change,
   keyframe/animation, audio/TTS, template, or reference-style match.
2. **Inspect:** read `.ai-editor/CONTEXT.md` and the relevant files. Note
   project `width`, `height`, `fps`, track ids, clip ids, and current timing.
3. **Plan exact times and values** (start/end seconds, durations, sourceIn,
   props, keyframe times). Keep edits local unless the user asked for a broad
   restructure.
4. **Edit files atomically**; keep `project.json` valid camelCase JSON. If
   adding a template, add `motion/<id>.ts` plus template metadata and clip.
5. **Validate mentally + with tools if available** (see
   `references/troubleshooting.md`):
   - JSON parses; unique clip/track ids; every `trackId` exists; kinds match;
     no negative starts/durations; `rootDir` untouched; keyframes sorted and
     within `[0, duration]`.
   - Motion module has `export function render`, no imports, restores context,
     reads props safely, uses no randomness/time.
6. **Reply concisely:** list files changed, time ranges/clip ids touched, and
   any preview-only/exporter limitations the user should know.
