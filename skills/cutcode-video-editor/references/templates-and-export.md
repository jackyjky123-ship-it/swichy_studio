# Templates, Clips & Export — CutCode Studio

## 1. How motion graphics connect to the timeline

A motion-graphics clip on `track-motion` (kind `motion_gfx`) contains:

```json
{
  "id": "clip-lt-1",
  "trackId": "track-motion",
  "kind": "motion_gfx",
  "name": "Kinetic Lower Third",
  "timelineStart": 1.5,
  "duration": 4,
  "motionModule": "motion/kinetic-lower-third.ts",
  "props": {
    "title": "Sara Chen",
    "subtitle": "Head of Product",
    "label": "INTERVIEW",
    "accentColor": "#38BDF8"
  },
  "transform": { "x": 0, "y": 0, "scale": 1, "rotation": 0, "opacity": 1 },
  "color": "#38BDF8",
  "notes": "Slides in at 1.5s, out at 5.5s"
}
```

Source resolution order (`resolveMotionSource` in `VideoStage.tsx`):

1. Files read from `motion/**/*.ts(x)` (`motionSources` keyed by relative path,
   e.g. `"motion/kinetic-lower-third.ts"`).
2. Manifest `templates[]` metadata matching `clip.motionModule` by
   `modulePath`/basename/id, using the optional `source` field (embedded TS
   source) if the module file is missing.
3. The built-in template catalog by id / module path / basename.

Prefer writing an actual `motion/<id>.ts` file. The `source` field in template
metadata is only a fallback/embedded copy and can become stale.

If no source is found, the preview shows a placeholder tile and reports
`"No motion source found for ..."`. A compile/runtime error shows the red
`MOTION ERROR` badge.

## 2. Built-in templates (6)

All built-ins are stored in `src/templates/builtinTemplates.ts` and are also
injected into the project manifest of new/demo projects as metadata. Their
source is written to `motion/<id>.ts` for `createDemoProject` and inserted by
the Template Library drawer; you can also copy their source into any new module.

| Template id | Name | Category | Default duration | Module path |
| :--- | :--- | :--- | :--- | :--- |
| `kinetic-lower-third` | Kinetic Lower Third | Lower Thirds | 4s | `motion/kinetic-lower-third.ts` |
| `caption-pop` | Caption Pop | Captions | 3s | `motion/caption-pop.ts` |
| `metric-counter` | Metric Counter | Data & KPIs | 4s | `motion/metric-counter.ts` |
| `title-reveal` | Title Reveal | Titles | 5s | `motion/title-reveal.ts` |
| `callout-badge` | Callout Badge | Callouts | 3.5s | `motion/callout-badge.ts` |
| `broll-frame` | B-Roll Frame | Frames | 5s | `motion/broll-frame.ts` |

Prop keys and defaults:

- **`kinetic-lower-third`** — `title` ("CutCode Studio"), `subtitle`
  ("AI-native motion graphics, rendered live"), `label` ("Motion GFX"),
  `accentColor` ("#38BDF8").
- **`caption-pop`** — `text` ("This changes everything"), `emphasis`
  ("everything"), `accentColor` ("#F59E0B"), `backgroundColor` ("#0B0D10"),
  `textColor` ("#FFFFFF").
- **`metric-counter`** — `label` ("Monthly Active Users"), `targetValue`
  (128400, number, keyframable), `prefix` (""), `suffix` ("+"), `trend` (12.5,
  keyframable), `trendLabel` ("vs last month"), `decimals` (0..3, default 0),
  `accentColor` ("#38BDF8").
- **`title-reveal`** — `title` ("CUTCODE STUDIO"), `subtitle` ("EDIT AT THE
  SPEED OF THOUGHT"), `accentColor` ("#38BDF8").
- **`callout-badge`** — `label` ("FEATURED"), `value` ("4K HDR"),
  `accentColor` ("#F59E0B"), `corner` ("top-right" | "top-left" |
  "bottom-right" | "bottom-left").
- **`broll-frame`** — `label` ("B-ROLL"), `accentColor` ("#38BDF8"),
  `position` ("right" | "left" | "center").

To use a built-in template in a project:

1. Ensure `motion/<id>.ts` exists (or copy the catalog source into it because
   a newly created project may not have module files yet).
2. Add the metadata to `project.json.templates[]` if you want it listed in
   `CONTEXT.md`, the Template Library, and the Properties inspector.
3. Insert a `motion_gfx` clip with `motionModule` and `props` overrides.

## 3. Template metadata (`TemplateMeta`)

```json
{
  "id": "custom-stat-card",
  "name": "Custom Stat Card",
  "description": "Accent card with a keyframable number and label",
  "category": "Data & KPIs",
  "defaultDuration": 4,
  "modulePath": "motion/custom-stat-card.ts",
  "propSchema": [
    {
      "key": "label",
      "label": "Label",
      "type": "text",
      "defaultValue": "Subscribers"
    },
    {
      "key": "value",
      "label": "Value",
      "type": "number",
      "defaultValue": 25000,
      "min": 0,
      "step": 100,
      "keyframable": true
    },
    {
      "key": "accentColor",
      "label": "Accent",
      "type": "color",
      "defaultValue": "#38BDF8"
    },
    {
      "key": "align",
      "label": "Alignment",
      "type": "select",
      "defaultValue": "center",
      "options": ["left", "center", "right"]
    }
  ],
  "tags": ["stat", "counter", "custom"]
}
```

Fields:

- `id`, `name`, `description`, `defaultDuration` (seconds) are required.
- `category`, `modulePath`, `source`, `tags` are optional; `propSchema` defaults
  to `[]`.
- `PropSchemaField`: `key`, `label`, `type` (`"text" | "color" | "number" |
  "boolean" | "select"`), `defaultValue` (string/number/boolean), optional
  `min`, `max`, `step`, `options` (for `select`), `keyframable` (boolean).
- Keep `propSchema` keys in sync with what the module reads from `state.props`.
  Provide a default for each key; `keyframable: true` advertises that a
  `prop.<key>` keyframe track is meaningful for numeric fields.
- `modulePath` must match `motion/<file>.ts`; module source should read props
  with fallbacks equal to `defaultValue`.

### Adding a custom template — checklist

1. Write `motion/custom-stat-card.ts` exporting `render(ctx, state)`.
2. Optionally add the metadata object to `project.json.templates` (unique id).
3. Insert the clip on `track-motion`, with `"kind": "motion_gfx"`,
   `"trackId": "track-motion"`, `motionModule: "motion/custom-stat-card.ts"`,
   and `props` values.
4. Keep existing template ids and clip ids unchanged unless asked.

## 4. Export behavior (FFmpeg backend)

`export_video` (Rust) builds one deterministic FFmpeg command:

1. **Base video canvas:** black `width×height` at `fps`, duration =
   `max(clip.timelineStart + clip.duration)` (or 1s if empty).
2. **A-cut and B-cut layers:** each non-muted/non-hidden clip with a
   `sourcePath` is added as an input, trimmed with
   `trim=start=<sourceIn>:duration=<duration>`, shifted to `timelineStart`,
   scaled down (`force_original_aspect_ratio=decrease`) and letterboxed/padded
   to the project size, then overlaid `0:0` only during
   `[timelineStart, timelineStart + duration)`. A-cut layers composite before
   B-cut layers (B on top). No clip `transform` (x/y/scale/rotation/opacity)
   and no keyframes are evaluated for A/B footage in the export.
3. **Motion overlay:** when `includeMotionOverlays` is true and the Export
   dialog's Canvas2D pass produced PNGs, the frontend renders
   `frame_%06d.png` (RGBA, one per frame at project `fps` for the full timeline)
   into `<project>/.cutcode_overlays/export_<timestamp>/` (or a supplied
   `overlayDir`) and the backend overlays the PNG sequence full-frame over all
   footage. The overlay pass uses the same `drawMotionFrame` compositor as the
   preview, so `motion_gfx` transforms/keyframes/props and all Canvas2D drawing
   are exported faithfully. The pass is capped at `maxFrames` (default 3600
   frames) and skips gracefully if Canvas2D/PNG encoding is unavailable.
4. **Audio:** A-cut/B-cut audio (when not muted and not on a muted track) and
   Voice clips are trimmed (`atrim=start=<sourceIn>:duration=<duration>`),
   `volume`-scaled (static `clip.volume`), optional `afade` in/out (`fadeIn`
   clamped to duration, `fadeOut` clamped and ending at clip end), delayed to
   `timelineStart`, resampled to 48kHz stereo, and mixed. Tracks/clips marked
   `muted` are silent. Video clips without an audio stream are auto-muted
   before the filter graph is built. `volume` keyframes are NOT applied in
   export.
5. Output: H.264/AAC MP4 (`-movflags +faststart`), optional CRF (default 20).

### What this means for your edits (preview vs export)

| Feature | Preview | Exported MP4 |
| :--- | :---: | :---: |
| A/B trim, sourceIn, timelineStart, duration, scale/pad to project size | ✅ | ✅ |
| A/B transforms (`x/y/scale/rotation/opacity`) | ✅ | ❌ ignored (full-frame) |
| A/B transform/opacity keyframes | ✅ | ❌ ignored |
| A/B/voice static `volume`, `fadeIn`, `fadeOut`, `muted` | ✅ | ✅ |
| `volume` keyframes | ✅ | ❌ ignored |
| `motion_gfx` clip drawing, timing, props, transforms/keyframes | ✅ | ✅ (overlay PNG pass) |
| Hidden/muted tracks | ✅ | ✅ |
| Crossfade between A/B clips via keyframed opacity | ✅ | ❌ hard/overlapping cut only |
| Custom Canvas2D wipe/flash overlay transitioning shots | ✅ | ✅ (use a short motion clip) |

Implications:

- Want a transition that survives export? Put a short `motion_gfx` clip over
  the cut point (wipe, color flash, geometric mask, slide overlay) and make
  sure its last frame clears completely. Do not rely on A/B opacity keyframes
  for the exported transition.
- Want a picture-in-picture look in the export? Remember A/B footage stays
  full-frame in the export; a `motion_gfx` overlay can draw an opaque frame
  around a transparent window (see `motion-graphics.md` §9), or you can design
  the story around full-frame cutaways.
- Want an animated camera move on A/B footage? Not supported in the current
  exporter. Express motion with `motion_gfx` overlays/titles/callouts; keep
  A/B transforms subtle or preview-only, and tell the user when a requested
  effect is preview-only.
- Need exported audio changes? Use static `volume`, `fadeIn`/`fadeOut`, and
  `muted`; split clips for ducking instead of volume keyframes.
- No schema fields for playback speed, cropping, arbitrary FFmpeg filters,
  nested sequences, or timeline transitions — do not invent them.
- The agent should not attempt to invoke the Tauri export command manually;
  the studio's Export button is the normal path (the user decides when to
  render an MP4). Only mention export details when relevant, and warn about the
  export limitations above.

### Overlay frame budget

The export pass renders `ceil(timelineDuration * fps)` PNG frames (capped at
3600 by default → 120s at 30fps). Long timelines with motion clips will be
slow to export. Keep motion_overlay clips focused; if the project is very long,
ensure the export dialog's limit covers the timeline or split the edit.
