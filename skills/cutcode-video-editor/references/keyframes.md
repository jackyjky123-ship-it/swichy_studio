# Keyframes & Clip Animation — CutCode Studio

Keyframes animate clip properties without editing the module source. They live
under `clip.keyframes` in `project.json` and are evaluated per frame in the
preview (and, for `motion_gfx` clips, in the export overlay pass because the
export renders motion frames through the same preview compositor).

## 1. Schema

```json
"keyframes": {
  "opacity": [
    { "id": "kf-1", "time": 0,    "value": 0, "easing": "easeOut" },
    { "id": "kf-2", "time": 0.35, "value": 1, "easing": "easeOut" }
  ],
  "x": [
    { "id": "kf-3", "time": 0,    "value": -180, "easing": "spring" },
    { "id": "kf-4", "time": 0.55, "value": 0,    "easing": "linear" }
  ],
  "prop.targetValue": [
    { "id": "kf-5", "time": 0,   "value": 0,    "easing": "easeOut" },
    { "id": "kf-6", "time": 1.2, "value": 1284, "easing": "easeOut" }
  ]
}
```

Each property maps to an array of objects:

| Field | Type | Notes |
| :--- | :--- | :--- |
| `id` | string | Unique within the project; use `kf-<slug>-<n>` or uuid |
| `time` | number | **Clip-local seconds**, `0 <= time <= clip.duration` |
| `value` | number | Numeric value (booleans/strings cannot be keyframed) |
| `easing` | string | `"linear"`, `"easeIn"`, `"easeOut"`, `"easeInOut"`, `"spring"` |

Unknown/misspelled property names are ignored by the resolver.

### Keyframable properties

| Property | Range / unit | Notes |
| :--- | :--- | :--- |
| `x`, `y` | pixels | Offset from frame center; positive = right/down |
| `scale` | multiplier | `1` = full frame; `0.32` = PiP-sized |
| `rotation` | degrees | Clockwise around frame center |
| `opacity` | `0..1` | Applied to video/CSS layers and motion overlay alpha |
| `volume` | `0..1` | Preview audio only; exporter uses static `volume` |
| `prop.<key>` | number | Overrides numeric `clip.props[key]` for motion_gfx clips |

`prop.<key>` only works when the template reads that key as a number from
`state.props`. If the module already animates the prop with its own progress
curve (many built-ins do, e.g. a counter's count-up), keyframing it stacks an
extra animation on top — read the module source first or keyframe only props the
module consumes as steady targets.

## 2. Resolution semantics (exact)

From `src/engine/keyframes.ts`:

- Arrays are sorted by `time` (stable for equal timestamps).
- Before the first keyframe the first value is held; after the last keyframe
  the last value is held.
- With a single keyframe, that value is returned for the whole clip.
- Between two keyframes `a` and `b`:
  `u = (time - a.time) / (b.time - a.time)`,
  `value = a.value + (b.value - a.value) * easing(a.easing, u)`.
  **The easing on the starting keyframe controls that segment** — the easing on
  the second keyframe only matters for the segment after it.
- `linear`: `t`
- `easeIn`: `t^3` (slow start)
- `easeOut`: `1 - (1 - t)^3` (fast start, soft landing)
- `easeInOut`: cubic in/out
- `spring`: `1 - e^(-6t) * cos(10t)` (overshoots slightly around 1, pinned to
  exactly 1 at `t = 1`)
- A keyframe track for `transform`/`volume` property overrides that static
  field for the whole clip (the static value is only a fallback when the track
  is absent/empty).
- `prop.<key>` keyframe tracks override `clip.props[key]` at each evaluated
  second. The fallback (if there are no frames) is the numeric prop value or
  `0`.

Timeline vs clip-local time:

```text
localTime = playheadTime - clip.timelineStart        (clamped 0..duration)
```

Always compute keyframe times relative to the clip start. When you move a clip
(`timelineStart` changes), keyframe `time`s stay unchanged and continue to
work. When you split or trim a clip, keyframes must be remapped (section 4).

## 3. Timing patterns

Let `D = clip.duration`.

### Fade in / out

```json
"opacity": [
  { "id": "kf-in-1",  "time": 0,      "value": 0, "easing": "easeOut" },
  { "id": "kf-in-2",  "time": 0.4,    "value": 1, "easing": "linear" },
  { "id": "kf-out-1", "time": 3.6,    "value": 1, "easing": "easeIn" },
  { "id": "kf-out-2", "time": 4.0,    "value": 0, "easing": "linear" }
]
```

(The middle `linear` keyframe holds value 1 from 0.4 to 3.6, then the `easeIn`
at `kf-out-1` shapes the fade to 0.) For `D > 4s`, put the last two keyframes at
`D - 0.4` and `D`.

### Slide in from left with a settle

```json
"x": [
  { "id": "kf-x1", "time": 0,    "value": -260, "easing": "easeOut" },
  { "id": "kf-x2", "time": 0.5,  "value": 0,    "easing": "linear" }
]
```

Use `"spring"` on the first keyframe if you want a slight overshoot past 0.
Slide out by adding `{ "time": D - 0.3, value: 0, easing: "easeIn" }` and
`{ "time": D, value: 260 }` (or `-260`) to `x`/`y`.

### Scale pop entrance

```json
"scale": [
  { "id": "kf-s1", "time": 0,    "value": 0.82, "easing": "spring" },
  { "id": "kf-s2", "time": 0.45, "value": 1,    "easing": "linear" }
]
```

Tiny values (`0`) can make text antialiasing flicker; start around `0.8–0.9`
and pair with an opacity fade. Overshoot (`spring`) works best on `scale` and
short moves.

### Rotation accent

```json
"rotation": [
  { "id": "kf-r1", "time": 0,    "value": -6, "easing": "spring" },
  { "id": "kf-r2", "time": 0.6,  "value": 0,  "easing": "linear" }
]
```

Remember `rotation` is degrees clockwise and the clip rotates around the frame
center (combine with `x`/`y` for corner-tilted callouts).

### Staggering multiple clips

Keyframes are per clip. To stagger elements (e.g. three callouts), either use
one motion module that staggers lines internally with `state.progress`, or add
separate `motion_gfx` clips with different `timelineStart` and matching
keyframes (each keyframe still starts at local `0`).

### Counters: two valid approaches

1. **Inside the module** (recommended for built-in `metric-counter`): keep
   `props.targetValue` static and let the module animate `0 → targetValue` with
   `state.progress`.
2. **Keyframed prop** (for custom modules that read the value directly):
   `clip.props.targetValue` is the fallback; `prop.targetValue` keyframes feed
   interpolated numbers into `state.props.targetValue` each frame. If you
   keyframe it, have the module draw `state.props.targetValue` directly without
   multiplying by its own progress curve.

### Audio fades / ducking

Use `fadeIn`/`fadeOut` + static `volume` for exported audio. `volume` keyframes
animate the preview player only; the current FFmpeg exporter does not evaluate
keyframes. For exported ducking, split the music clip around the voice range and
set lower `volume` on the segment(s) with short `fadeIn`/`fadeOut`.

## 4. Split / trim remapping (manual projection edits)

`timelineOps.ts` handles this in the UI, but when editing `project.json`
directly do the math yourself.

### Split at timeline time `T` (offset `O = T - clip.timelineStart`)

For each property track `frames`:

- **Left half** (`duration = O`): keep frames with `time <= O`. Drop frames
  after `O`. Clamp the last kept frame to `O` if needed. (A keyframe exactly at
  `O` belongs to the left; the right half gets its continuation value at `0`.)
- **Right half** (`timelineStart = T`, `duration = oldDuration - O`): keep
  frames with `time >= O` and set `time = time - O`.
- **Boundary continuation** when no keyframe sits exactly at `O`: compute the
  value at `O` (using the segment easing) and add a keyframe at `O` to the left
  and at `0` to the right with that value. The right half's first segment keeps
  the original easing only if you also carry a keyframe at its original time
  minus `O`. Simplest exact approach:
  - left: append `{ id: newId(), time: O, value: vAtO, easing: "linear" }`
  - right: prepend `{ id: newId(), time: 0, value: vAtO, easing: <easing of segment active at O> }`
  — but the original next keyframe already carries its own easing, so the new
  right start should use the easing that was active at `O` to preserve the curve.
- Ensure every resulting `time` is within `[0, newDuration]` and ids stay unique
  (generate fresh ids for duplicated boundary frames).

### Trim start by `delta` (new start later by `delta`)

- `duration -= delta`, `sourceIn += delta` (media clips only),
  `timelineStart += delta`.
- Shift keyframe times by `-delta`, then clamp every time into
  `[0, newDuration]` and drop frames that ended up entirely before `0` (or
  collapse the first surviving value back to `0` if you want to preserve
  interpolation). A frame at old time `delta` becomes new time `0`.

### Trim end to new duration `newD`

- `duration = newD`.
- Keep keyframes with `time <= newD`; clamp the last frame or add a boundary
  frame at `newD` if an animation should finish by the new end.
- `sourceIn` unchanged.

### Delete a clip

Remove its `keyframes` too (they are inside the clip object, so deletion is
automatic). Do not leave orphan keyframe arrays elsewhere.

## 5. Common mistakes

- Using timeline time instead of clip-local time in `time` (a clip starting at
  `timelineStart: 5` with keyframes at `time: 5` will never reach them during
  its local `0..duration`).
- Expecting A/B footage keyframed opacity to crossfade in exported MP4 — the
  preview animates it, the exporter ignores A/B transform/keyframes. Use a
  `motion_gfx` wipe/flash overlay or hard cuts for exported transitions.
- Putting easing on the ending keyframe and expecting it to shape the incoming
  segment; easing belongs to the segment **starting** at that keyframe.
- Keyframing `prop.title` (string) — prop keyframes are numeric only.
- Negative or zero-length segments; duplicate timestamps are allowed (instant
  jump if `span <= 0` returns the end value) but avoid nonzero duplicate times
  with conflicting values.
- Forgetting to update keyframe times after manually trimming/splitting.
- Promise of exported volume keyframes — use `fadeIn`/`fadeOut` + static
  `volume` instead.
