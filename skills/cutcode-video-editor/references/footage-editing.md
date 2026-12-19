# Footage Editing Recipes — CutCode Studio

Use these recipes when editing `project.json` timeline content. All examples
assume the canonical tracks `track-motion`, `track-bcut`, `track-acut`,
`track-voice` and times in seconds.

## 1. Clip anatomy

```json
{
  "id": "clip-acut-intro",
  "trackId": "track-acut",
  "kind": "a_cut",
  "name": "Host Intro",
  "timelineStart": 0,
  "duration": 6,
  "sourcePath": "assets/a-cut/host.mp4",
  "sourceIn": 2.0,
  "sourceDuration": 14.0,
  "volume": 1,
  "muted": false,
  "fadeIn": 0.15,
  "fadeOut": 0.2,
  "transform": { "x": 0, "y": 0, "scale": 1, "rotation": 0, "opacity": 1 },
  "color": "#34D399",
  "notes": "keep head nod at 2.4s"
}
```

- `timelineStart + duration` = timeline end.
- For media (`a_cut`, `b_cut`, `voice`), the source plays from `sourceIn` for
  `duration` seconds. `sourceDuration` is advisory metadata used by the UI to
  clamp trims; keep it accurate.
- `motion_gfx` clips have no `sourcePath`/`sourceIn`; they use `motionModule`
  + `props`.
- Safe source trimming: never let `sourceIn + duration` exceed the real media
  duration when known.

## 2. Cut operations

### Split a clip at timeline time `T`

Only split when `timelineStart + 0.05 <= T <= timelineStart + duration - 0.05`.

For a normal media clip:

```text
offset = T - clip.timelineStart
left:  same id, duration = offset
right: new id, timelineStart = T, duration = oldDuration - offset,
       sourceIn = oldSourceIn + offset (keep same sourcePath, sourceDuration,
       trackId, kind, color, notes; copy other fields)
```

For `motion_gfx` clips:
- Both halves keep `motionModule` and `props`.
- Right half restarts local time (`state.time` / keyframe time from 0); if the
  animation should continue seamlessly, change right clip's `props`/module or
  avoid splitting motion clips unless asked.

For keyframes on any clip (clip-local seconds):
- Keep frames with `time <= offset` on the left.
- On the right, keep frames with `time >= offset` and subtract `offset`.
- If no keyframe exists exactly at `offset`, insert a boundary keyframe on both
  halves with the interpolated value and the previous segment's easing. (Or
  simplify by reshaping the animation cleanly after the split if exact
  continuity is not required.)

Example: split `clip-acut-1` (start 0, duration 8, sourceIn 0) at `T = 3.2`:

```json
[
  {
    "id": "clip-acut-1",
    "trackId": "track-acut",
    "kind": "a_cut",
    "name": "Host A-Roll",
    "timelineStart": 0,
    "duration": 3.2,
    "sourcePath": "assets/a-cut/host.mp4",
    "sourceIn": 0,
    "sourceDuration": 12,
    "volume": 1,
    "transform": { "x": 0, "y": 0, "scale": 1, "rotation": 0, "opacity": 1 },
    "color": "#34D399"
  },
  {
    "id": "clip-acut-1-b",
    "trackId": "track-acut",
    "kind": "a_cut",
    "name": "Host A-Roll",
    "timelineStart": 3.2,
    "duration": 4.8,
    "sourcePath": "assets/a-cut/host.mp4",
    "sourceIn": 3.2,
    "sourceDuration": 12,
    "volume": 1,
    "transform": { "x": 0, "y": 0, "scale": 1, "rotation": 0, "opacity": 1 },
    "color": "#34D399"
  }
]
```

Use `generateId`-like unique ids (e.g. `clip-<slug>-<n>` or a uuid). Never
duplicate an existing clip id.

### Trim in/out

- **Trim start** by `delta` seconds (positive = later):
  - `timelineStart += delta`
  - `duration -= delta`
  - `sourceIn += delta` for media clips (not `motion_gfx`)
  - Shift keyframe times by `-delta`, clamp to `[0, newDuration]`.
  - Keep `duration >= 0.05`.
- **Trim end** to timeline end `E`:
  - `duration = E - timelineStart` (clamped to `>= 0.05`, and to
    `sourceDuration - sourceIn` when `sourceDuration` is set).
  - `sourceIn` unchanged; clamp keyframes into `[0, newDuration]`.

### Move / reorder

Change `timelineStart` only; keyframes are clip-local and do not need changing.
When moving adjacent clips, keep gaps/overlaps intentional on the same track.
On `a_cut`, keep the primary story contiguous unless the user asked for a gap.
On `b_cut`, clips may overlap each other only if intentional; prefer separate
non-overlapping cutaways.

### Ripple delete / close gap

Delete the clip(s), then shift every later clip on the **same track** earlier by
the removed duration (clamp at 0). If deleting a main A-cut clip and the user
wants all layers to stay in sync, shift other tracks' clips at/after the same
timeline point by the same amount — state what you did.

### Delete selected clips

Remove matching `clip.id` entries. Also remove references to deleted ids in
`selectedClipIds` (that field lives in the request, not `project.json`).

## 3. Layering A-cut and B-cut

- Preview/export draw A-cut first, then B-cut on top, then motion overlay.
- B-roll cutaway over speech:

```json
{
  "id": "clip-bcut-demo",
  "trackId": "track-bcut",
  "kind": "b_cut",
  "name": "Screen Capture",
  "timelineStart": 2,
  "duration": 3,
  "sourcePath": "assets/b-cut/screen-capture.mp4",
  "sourceIn": 0.5,
  "sourceDuration": 10,
  "volume": 0,
  "muted": true,
  "transform": { "x": 0, "y": 0, "scale": 1, "rotation": 0, "opacity": 1 },
  "color": "#FB923C"
}
```

Mute or lower B-roll audio so it does not fight the A-cut/Voice audio.

### Picture-in-picture B-roll (preview transform)

Scale and offset the B-cut around its center:

```text
to place a scaled clip of scale s at the bottom-right with margin m:
x = width/2  - m - (width  * s) / 2
y = height/2 - m - (height * s) / 2
```

Example: 1920×1080, `scale = 0.32`, margin 72px →
`x = 960 - 72 - 307.2 = 580.8`, `y = 540 - 72 - 172.8 = 295.2`.

Use a `motion_gfx` module for any decorative frame/glow that must appear in the
exported MP4, and remember footage transforms are preview-only in the current
FFmpeg exporter (see `templates-and-export.md`).

## 4. Transitions between shots

There is no `transition` field. Remember the export limitation: A/B opacity
keyframes and transforms animate **preview only**; the exported MP4 draws A/B
footage full-frame with hard in/out points. For transitions that must appear in
the exported MP4, use a short `motion_gfx` overlay clip over the cut (wipe,
color flash, geometric mask, title swipe) — see `motion-graphics.md` §8.

### Crossfade / dissolve (preview-only)

Overlap the outgoing and incoming clips on the timeline by the transition
duration (e.g. 0.35s), then keyframe opacity:

Outgoing clip at overlapping interval `[T, T + 0.35]`:
```json
"keyframes": {
  "opacity": [
    { "id": "out-a", "time": 0, "value": 1, "easing": "linear" }
  ]
}
```
Better: compute clip-local times precisely:
- outgoing: opacity 1 at `localT`, 0 at `localT + 0.35` with easing `"easeInOut"` (or `"linear"`).
- incoming: opacity 0 at `localT`, 1 at `localT + 0.35` with easing `"easeOut"`.

Because preview draws A-cut then B-cut, overlapping an A-cut outgoing clip and
a B-cut incoming clip naturally puts the incoming clip above. If both are
A-cut clips, the later one in the clips array is drawn on top; keep overlap
short and idempotent. This crossfade is visible in the preview only — the
FFmpeg export will cut/overlap hard at the clip boundaries.

### Wipe / slide / zoom transition (exported)

Use a short `motion_gfx` clip (0.3–0.6s) over the cut point to draw a sweeping
bar, gradient wipe, flash, or geometric reveal. Still overlap or hard-cut the
footage underneath. Keep the motion module deterministic and exiting cleanly
(transparent at start and end). This overlay is included in the exported MP4.

### Hard cut rhythm

For reference-style pacing, place cuts on beats/emphasis. Shorter A-roll
segments (2–4s) + B-roll cutaways (1.5–3s) feel energetic; longer 5–8s
segments feel calmer. Keep at least 0.05s per clip.

## 5. Audio editing

- **Voice track** clips: `sourcePath` under `assets/voice/` (e.g.
  `assets/voice/narration.wav`), `volume` 0..1, `muted`, `fadeIn`, `fadeOut`.
  Voice clips can be trimmed/split/moved like media clips.
- **Music / ambience**: place on voice or media track with low `volume` (e.g.
  `0.18`–`0.3`), trim under speech, add 0.2–0.5s fades.
- **Ducking pattern**: split the music into segments around speech and lower
  its `volume`, or set static low volume. `volume` keyframes animate preview
  only in the current exporter; use `fadeIn`/`fadeOut` + static `volume` for
  exported audio changes.
- **Mute track or clip:** `track.muted = true` or `clip.muted = true`; hidden
  video track uses `track.hidden = true`.
- **TTS:** the Speech modal synthesizes voice audio into `assets/voice/` and
  adds/updates a voice clip with `waveformPeaks`. If asked to add a
  voiceover clip manually, only reference a file that actually exists.

## 6. Captions / subtitles

Captions are Canvas2D motion graphics clips on `track-motion`:

1. Add or edit a module `motion/captions-<slug>.ts`.
2. Insert one `motion_gfx` clip per caption or one clip covering a phrase range;
   store the text and emphasis in `props` (or embed timed lines directly in
   the module when there are many).
3. Keep captions inside safe area, bottom-centered (e.g. around 82–90% height),
   with 44px+ text at 1080p, strong contrast, max 2 lines, and an entrance/exit
   at each caption boundary. Highlight a keyword with an accent color.

For a timed multi-line caption sequence, use `state.time` (clip-local) to pick
the active line; ensure the clip `duration` covers all lines and the final
frame clears cleanly.

## 7. Matching a reference video

The attached reference storyboard has 8 frames in
`.ai-editor/reference_frames/`. Inspect them and infer:

1. **Shot rhythm:** estimate cuts/key beats across the 8 samples and translate
   to segment lengths on this timeline.
2. **Framing:** full-bleed A-roll vs B-roll cutaways; where titles/captions sit.
3. **Motion style:** fast spring slide-ins, slow fades, typewriter, counters,
   wipes; reproduce with easing helpers in motion modules/keyframes.
4. **Palette/type:** sample approximate colors and use them for `accentColor`,
   backgrounds, and highlight bars; use Inter/system-ui at bold weights.
5. **Audio vibe:** if there's a voice track, align B-roll/emphasis to it.

Apply changes to the current project's existing footage and clips; do not
discard the user's edit unless explicitly asked to rebuild from scratch.

## 8. Adding new footage from assets

If the user has already imported media, list `assets/` first and reference the
actual relative path. New clip recipe:

```json
{
  "id": "clip-<unique>",
  "trackId": "track-bcut",
  "kind": "b_cut",
  "name": "New B-Roll",
  "timelineStart": 4,
  "duration": 3,
  "sourcePath": "assets/b-cut/my-clip.mp4",
  "sourceIn": 0,
  "sourceDuration": 8.5,
  "volume": 0,
  "muted": true,
  "transform": { "x": 0, "y": 0, "scale": 1, "rotation": 0, "opacity": 1 },
  "color": "#FB923C"
}
```

Prefer using exact media durations from `CONTEXT.md` or probe tools if
available (ffprobe). Never reference a `sourcePath` that does not exist — the
preview shows "Media unavailable".
