# Motion Graphics Recipes — CutCode Studio

Every `motion_gfx` clip points at `motion/<name>.ts`, a self-contained
TypeScript Canvas2D module. The studio renders it live in the preview and at
every frame in the export overlay pass. No React, no imports, no DOM, no
assets — just deterministic `ctx` drawing driven by clip state.

## 1. Runtime contract

```ts
export function render(
  ctx: CanvasRenderingContext2D,
  state: {
    width: number;      // manifest.width (e.g. 1920)
    height: number;     // manifest.height (e.g. 1080)
    time: number;       // seconds since the clip started (clip-local)
    duration: number;   // clip.duration in seconds
    progress: number;   // clamp(time / duration, 0, 1)
    props: Record<string, string | number | boolean>;
  }
): void
```

Execution model (`src/engine/motionRunner.ts` + `VideoStage.tsx`):

1. The module is transpiled with Sucrase (`typescript` + `imports`). `require`
   always throws; there is no module resolution.
2. At render time, the overlay loop finds active `motion_gfx` clips at timeline
   time `T`, computes clip-local `localTime = T - timelineStart`, resolves
   keyframed `transform`/`opacity`/`props`, and applies the transform around
   the frame center:
   `translate(width/2 + x, height/2 + y) → rotate(rotation°) → scale(scale) → translate(-width/2, -height/2)`,
   with `globalAlpha = opacity`.
3. `renderMotion` wraps the call in its own `ctx.save()` / `ctx.restore()`.
   Still save/restore around any state you change so helper functions are safe.
4. Compile errors, missing `render` export, and thrown runtime errors are
   caught and drawn as a red **MOTION ERROR** diagnostic badge in preview.
   They never crash the app — but they will look broken.
5. Active clips are half-open: `[timelineStart, timelineStart + duration)`.
   A motion clip stops drawing at its end; do not rely on rendering after
   `progress === 1`.
6. Clip opacity of `0` hides the overlay; the canvas itself is cleared every
   frame, so transparency works naturally over footage.

Allowed: standard Canvas2D API (`fillRect`, paths, gradients, `fillText`,
`measureText`, `shadowBlur`, `clip`, `lineDash`, transforms, etc.), plain
TypeScript/JavaScript. Avoid: `import`, `require`, `fetch`, `Image`,
`document`, `window`, `localStorage`, `setTimeout`, `requestAnimationFrame`,
`async` work, `Math.random()`, `Date.now()`, `performance.now()`.
Date/random-based animation differs between preview and export.

## 2. Coordinating a 1920×1080 design

Draw in project pixels (`state.width` × `state.height`). For layouts that were
designed at 1920×1080, scale with `u` and anchor from edges:

```ts
const w = Number(state.width) || 1920;
const h = Number(state.height) || 1080;
const u = Math.min(w / 1920, h / 1080);
const p = Math.max(0, Math.min(1, Number(state.progress) || 0));
const duration = Number(state.duration) || 1;
const t = Number(state.time) || 0;
```

Safe areas at 1080p: keep key text ≥ 80px from left/right, ≥ 100px from
top/bottom (the preview's safe-zone guide draws 5%/10% guides). Typical type
scale at 1080p:

- main headline: `84px+` bold, single line preferred
- supporting text: `44px+` medium
- tiny labels/chips: `24–28px` bold uppercase with tracking
- corner radius: `12–24px`; card padding: `24–48px`
- stroke/rule weights: `3–10px`; use strong contrast (dark ink on light pill or
  light ink on dark translucent panel with soft shadow)

Every frame should read in under a second. One focal element beats five
competing elements.

## 3. Helpers worth copying into each module

Modules cannot share code via imports, so paste only the helpers a module uses.

```ts
const clamp = (v: number, lo = 0, hi = 1): number =>
  Math.max(lo, Math.min(hi, Number.isFinite(v) ? v : lo));

const lerp = (a: number, b: number, t: number): number => a + (b - a) * t;

const easeOut = (v: number): number => {
  const c = clamp(v);
  return 1 - Math.pow(1 - c, 3);
};

const easeIn = (v: number): number => {
  const c = clamp(v);
  return c * c * c;
};

const easeInOut = (v: number): number => {
  const c = clamp(v);
  return c < 0.5 ? 4 * c * c * c : 1 - Math.pow(-2 * c + 2, 3) / 2;
};

// Deterministic under-damped spring with a small overshoot around 1.
const spring = (v: number): number => {
  const c = clamp(v);
  if (c <= 0) return 0;
  if (c >= 1) return 1;
  return 1 - Math.exp(-6 * c) * Math.cos(10 * c);
};

// Deterministic pseudo-random in [0, 1) from integer inputs (never Math.random).
const hash01 = (n: number): number => {
  const x = Math.sin(n * 127.1 + 311.7) * 43758.5453123;
  return x - Math.floor(x);
};

type Props = Record<string, string | number | boolean>;
const strProp = (props: Props, key: string, fallback: string): string => {
  const value = props ? props[key] : undefined;
  return typeof value === "string" && value.trim() ? value : fallback;
};
const numProp = (props: Props, key: string, fallback: number): number => {
  const value = props ? props[key] : undefined;
  if (typeof value === "number" && Number.isFinite(value)) return value;
  if (typeof value === "string" && value.trim() !== "") {
    const parsed = Number(value);
    if (Number.isFinite(parsed)) return parsed;
  }
  return fallback;
};
const colorProp = (props: Props, key: string, fallback: string): string => {
  const value = props ? props[key] : undefined;
  return typeof value === "string" && value.trim() ? value : fallback;
};
```

Timing windows:

```ts
// 0..1 progress inside a sub-window of the clip
const windowProgress = (start: number, end: number): number =>
  clamp((p - start) / Math.max(1e-6, end - start));

const enter = easeOut(windowProgress(0, 0.22));
const exit = p > 0.88 ? easeIn(windowProgress(0.88, 1)) : 0;
const visible = enter * (1 - exit); // multiply into alpha/offsets
```

Stagger elements: `stagger(p, index, count, perItem)` or give each line its own
`windowProgress(0.08 + i * 0.06, 0.3 + i * 0.06)`.

## 4. Text: measure, wrap, fit

`fillText` does not wrap. Use a helper that measures with the current
`ctx.font`, breaks on spaces, and clamps lines:

```ts
function wrapLines(
  ctx: CanvasRenderingContext2D,
  text: string,
  maxWidth: number,
  maxLines = 2
): string[] {
  const words = text.replace(/\s+/g, " ").trim().split(" ").filter(Boolean);
  const lines: string[] = [];
  let line = "";
  for (const word of words) {
    const next = line ? line + " " + word : word;
    let width = 0;
    try {
      width = ctx.measureText(next).width;
    } catch {
      width = next.length * 28;
    }
    if (line && width > maxWidth) {
      lines.push(line);
      line = word;
    } else {
      line = next;
    }
  }
  if (line) lines.push(line);
  if (lines.length <= maxLines) return lines;
  const kept = lines.slice(0, maxLines);
  const last = kept[maxLines - 1];
  let trimmed = last;
  try {
    while (trimmed.length > 1 && ctx.measureText(trimmed + "…").width > maxWidth) {
      trimmed = trimmed.slice(0, -1);
    }
  } catch {
    // keep as-is
  }
  kept[maxLines - 1] = trimmed + "…";
  return kept;
}
```

Fit an oversized headline by shrinking the font until the longest line fits
(`for (let size = start; size >= min; size -= 2) { ctx.font = ...; if (measure ≤ maxWidth) break; }`).

Typography defaults: `700`/`800` weight, `"Inter", system-ui, sans-serif` for
UI/prose, `"JetBrains Mono", ui-monospace, monospace` for counters/labels.
Set `textBaseline` and `textAlign` explicitly before each `fillText`; restore or
reset them.

## 5. Recipe: kinetic lower third (slide in from left, exit bottom)

```ts
export function render(ctx: CanvasRenderingContext2D, state: any): void {
  const w = Number(state.width) || 1920;
  const h = Number(state.height) || 1080;
  const u = Math.min(w / 1920, h / 1080);
  const p = clamp(Number(state.progress));
  const props = state.props || {};
  const title = strProp(props, "title", "CutCode Studio");
  const subtitle = strProp(props, "subtitle", "Edit at the speed of thought");
  const accent = colorProp(props, "accentColor", "#38BDF8");

  const enter = easeOut(p / 0.24);
  const exit = p > 0.9 ? easeIn((p - 0.9) / 0.1) : 0;
  const alpha = clamp(enter * (1 - exit));
  if (alpha <= 0) return;

  const marginX = 96 * u;
  const panelW = Math.min(860 * u, w - marginX * 2);
  const panelH = 168 * u;
  const baseY = h - 110 * u - panelH;
  const slideX = (1 - enter) * -110 * u;

  ctx.save();
  ctx.globalAlpha = alpha;
  ctx.translate(slideX, 0);

  ctx.shadowColor = "rgba(0,0,0,0.5)";
  ctx.shadowBlur = 30 * u;
  ctx.shadowOffsetY = 12 * u;
  ctx.fillStyle = "rgba(14,18,24,0.92)";
  ctx.beginPath();
  ctx.roundRect(marginX, baseY, panelW, panelH, 18 * u);
  ctx.fill();
  ctx.shadowColor = "transparent";
  ctx.shadowBlur = 0;
  ctx.shadowOffsetY = 0;

  // Accent bar grows with the entrance.
  const barW = 10 * u;
  const barH = panelH * (0.3 + 0.7 * enter);
  ctx.fillStyle = accent;
  ctx.beginPath();
  ctx.roundRect(marginX + 24 * u, baseY + (panelH - barH) / 2, barW, barH, barW / 2);
  ctx.fill();

  // Ensure roundRect exists in your runtime; if unsure, draw a plain rect
  // (all modern Chromium/webviews support ctx.roundRect).

  const textX = marginX + 54 * u;
  ctx.textAlign = "left";
  ctx.textBaseline = "alphabetic";
  ctx.fillStyle = "#F8FAFC";
  ctx.font = `700 ${Math.round(52 * u)}px "Inter", system-ui, sans-serif`;
  ctx.fillText(wrapLines(ctx, title, panelW - 90 * u, 1)[0], textX, baseY + 86 * u);

  ctx.globalAlpha = alpha * easeOut((p - 0.12) / 0.3);
  ctx.fillStyle = "rgba(226,232,240,0.8)";
  ctx.font = `500 ${Math.round(24 * u)}px "Inter", system-ui, sans-serif`;
  ctx.fillText(wrapLines(ctx, subtitle, panelW - 90 * u, 1)[0], textX, baseY + 130 * u);

  ctx.restore();
}
```

Keep panel/card backgrounds translucent (`rgba(14,18,24,0.88–0.94)`) so they
sit comfortably over footage; use `ctx.roundRect` (or a manual quadratic path)
for rounded panels. The built-in `kinetic-lower-third` module has a manual
`roundedRect` helper if you need compatibility with older canvas mocks.

## 6. Recipe: word-pop caption with highlighted keyword

```ts
// Inside render(): centered pill near the bottom, 1–2 lines at 1080p.
const text = strProp(props, "text", "This changes everything");
const emphasis = strProp(props, "emphasis", "").toLowerCase();
const accent = colorProp(props, "accentColor", "#F59E0B");
const bg = colorProp(props, "backgroundColor", "#0B0D10");
const ink = colorProp(props, "textColor", "#FFFFFF");

const pop = spring(clamp(p / 0.3));
const words = text.split(" ").filter(Boolean);
const fontSize = Math.round(54 * u);
ctx.font = `800 ${fontSize}px "Inter", system-ui, sans-serif`;
const space = ctx.measureText(" ").width;
const widths = words.map((word) => ctx.measureText(word).width);
const totalW = widths.reduce((a, b) => a + b, 0) + space * (words.length - 1);
const maxW = w - 260 * u;
const scale = totalW > maxW ? maxW / totalW : 1;

ctx.save();
ctx.translate(w / 2, h - 150 * u);
ctx.scale(scale * (0.86 + 0.14 * pop), scale * (0.86 + 0.14 * pop));
ctx.globalAlpha = clamp(p / 0.12) * (p > 0.9 ? clamp((1 - p) / 0.1) : 1);

const padX = 34 * u;
const pillW = totalW + padX * 2;
const pillH = fontSize * 1.9;
ctx.fillStyle = bg;
ctx.beginPath();
ctx.roundRect(-pillW / 2, -pillH / 2, pillW, pillH, pillH / 2);
ctx.fill();

ctx.textBaseline = "middle";
ctx.textAlign = "left";
let x = -totalW / 2;
words.forEach((word, i) => {
  const isEmphasis =
    emphasis.length > 0 && word.toLowerCase().replace(/[^a-z0-9]/g, "") ===
      emphasis.replace(/[^a-z0-9]/g, "");
  ctx.fillStyle = isEmphasis ? accent : ink;
  ctx.fillText(word, x, 2 * u);
  x += widths[i] + space;
});
ctx.restore();
```

Caption rules: max 2 lines, 44px+ at 1080p, bottom-centered ~82–90% height,
high contrast, and a visible enter/exit beat. For line-by-line sequences, use
`state.time` and show lines whose interval contains `state.time`;
`clip.duration` must cover all lines.

## 7. Recipe: animated metric counter card

```ts
const label = strProp(props, "label", "Monthly Active Users");
const target = numProp(props, "targetValue", 128400);
const prefix = strProp(props, "prefix", "");
const suffix = strProp(props, "suffix", "+");
const decimals = Math.max(0, Math.min(3, Math.round(numProp(props, "decimals", 0))));
const accent = colorProp(props, "accentColor", "#38BDF8");
const trend = numProp(props, "trend", 12.5);

const countP = easeOut(windowProgress(0.08, 0.72));
const shown = target * countP;
const formatted = shown.toLocaleString("en-US", {
  minimumFractionDigits: decimals,
  maximumFractionDigits: decimals,
});
const valueText = prefix + formatted + suffix;

// Card: 520×300 at 1080p, centered or anchored via safe area; dark glass panel,
// accent top rule, small uppercase label, 72–96px value, trend chip with ▲/▼.
// Progress bar fills with countP and ends at the accent color.
```

Avoid `toLocaleString` options that differ across engines? Chromium/WebView2/WebKit
agree for `en-US`; if a test mocks `ctx` only, formatting still works in JS.
For deterministic rounding across locales, pass `"en-US"` explicitly.

## 8. Recipe: transition/wipe overlay module

For an exported wipe/flash between shots, add a short `motion_gfx` clip over
the cut point (see `footage-editing.md`). Example diagonal accent wipe:

```ts
const accent = colorProp(props, "accentColor", "#38BDF8");
const p = clamp(Number(state.progress));
// Sweep in during 0–0.45, hold briefly, sweep out during 0.55–1.
const cover = p < 0.5 ? easeInOut(p / 0.45) : easeInOut((1 - p) / 0.45);
if (cover <= 0.001) return;
ctx.save();
const skew = 220 * u;
const x = -skew + (w + skew * 2) * cover;
ctx.fillStyle = accent;
ctx.beginPath();
ctx.moveTo(x - 160 * u, 0);
ctx.lineTo(x + 160 * u, 0);
ctx.lineTo(x + 160 * u - skew, h);
ctx.lineTo(x - 160 * u - skew, h);
ctx.closePath();
ctx.fill();
// Optional second thinner white stripe trailing 36px behind for depth.
ctx.restore();
```

Make sure the sweep fully clears the frame at `p ≈ 0.5` and is gone
(`cover ≈ 0`) at both ends so it doesn't leave a partial shape behind.

## 9. Exported picture-in-picture / framing masks

A motion_gfx overlay sits above A-cut and B-cut footage and is exported as an
RGBA PNG sequence, so it can frame or mask the footage beneath:

- Draw opaque panels around a rectangular "window" (four `fillRect`s) to leave
  a transparent window where the footage below shows through — this looks like
  a picture-in-picture frame in the MP4.
- Add a 4–8px accent border, corner brackets, label chip, and subtle drop
  shadow **outside** the window; keep the window itself fully cleared
  (untouched) so the footage is not tinted.
- The underlying video is still positioned full-frame by the exporter (no
  crop/zoom/pan for footage in export). You cannot reposition the footage
  within the window from a motion module; pick a window region that frames the
  centered area well.

## 10. Quality checklist for every module

- Compiles as standalone TypeScript; `export function render` exists; no
  imports or external references.
- Uses only `state` + `props`; deterministic across repeated calls; no random,
  clocks, network, or async.
- `ctx.save()` / `ctx.restore()` balanced on every path, including early
  returns after `save`.
- No text clipping: wrap/fit within safe area; works at 16:9 and scales via
  `u` for other resolutions.
- `progress = 0` frame shows nothing or a clean entrance start; `progress = 1`
  frame ends cleanly (or holds intentionally) without a stuck half-animation.
- Props read with safe fallbacks and sensible defaults matching `propSchema`;
  never renders `"undefined"` or `"NaN"`.
- No reliance on previously drawn canvas state; every call starts fresh.
- For exported output: consider running `npx tsc --noEmit` (if the module lives
  in a TS project) or paste into the studio preview and scrub to
  `progress = 0, 0.5, 1` to verify no MOTION ERROR badge.
