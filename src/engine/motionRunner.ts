import { transform } from "sucrase";
import type { PropValue } from "../types/project";

/** Values a motion-graphics template can receive through `state.props`. */
export type MotionProps = Record<string, PropValue>;

/** State passed to every motion module's `render(ctx, state)` function. */
export interface MotionRenderState {
  /** Project canvas width in pixels (e.g. 1920). */
  width: number;
  /** Project canvas height in pixels (e.g. 1080). */
  height: number;
  /** Seconds elapsed since the clip started. */
  time: number;
  /** Clip duration in seconds. */
  duration: number;
  /** Normalized progress across the clip, 0..1. */
  progress: number;
  /** Template prop values resolved from the clip's `props`. */
  props: MotionProps;
}

/** Signature of the named `render` export a motion module must provide. */
export type MotionRenderFn = (
  ctx: CanvasRenderingContext2D,
  state: MotionRenderState,
) => void;

/** A compiled (or error-flagged) motion module. Always safe to inspect. */
export interface MotionRenderModule {
  id: string;
  source: string;
  /** Transpiled CommonJS output; empty when transpilation failed. */
  compiled: string;
  ok: boolean;
  /** Human-readable diagnostics when `ok` is false, otherwise null. */
  error: string | null;
  /** Render function, or null when compilation / export extraction failed. */
  render: MotionRenderFn | null;
}

/**
 * Result returned by {@link compileMotionSource}. `module` is always present
 * (error-flagged on failure) so callers can either check `result.ok` or pass
 * the result object straight into {@link renderMotion}.
 */
export type MotionCompileResult =
  | { ok: true; module: MotionRenderModule; error: null }
  | { ok: false; module: MotionRenderModule; error: string };

/** Result returned by {@link renderMotion}. Never throws. */
export interface MotionRenderOutcome {
  ok: boolean;
  error: string | null;
}

export type MotionModuleInput =
  | string
  | MotionRenderModule
  | MotionCompileResult;

const MAX_COMPILE_CACHE_ENTRIES = 64;
const compileCache = new Map<string, MotionCompileResult>();

function formatError(error: unknown): string {
  if (error instanceof Error) {
    const message = error.message || "";
    const name = error.name && error.name !== "Error" ? error.name : "";
    if (name && message) return `${name}: ${message}`;
    if (message) return message;
    if (name) return name;
    return "Unknown error";
  }
  if (typeof error === "string") return error || "Unknown error";
  try {
    const text = String(error);
    return text || "Unknown error";
  } catch {
    return "Unknown error";
  }
}

function failedCompile(
  source: string,
  id: string,
  error: string,
  compiled = "",
): MotionCompileResult {
  const module: MotionRenderModule = {
    id,
    source,
    compiled,
    ok: false,
    error,
    render: null,
  };
  return { ok: false, module, error };
}

function buildCompileResult(source: string, id: string): MotionCompileResult {
  let compiled = "";
  try {
    compiled = transform(source, {
      transforms: ["typescript", "imports"],
      production: true,
      filePath: id.endsWith(".ts") || id.endsWith(".tsx") ? id : `${id}.ts`,
    }).code;
  } catch (error) {
    return failedCompile(source, id, `Compile error: ${formatError(error)}`);
  }

  try {
    const exportsObject: Record<string, unknown> = {};
    const moduleObject: { exports: unknown } = { exports: exportsObject };
    const deniedRequire = (specifier: string): never => {
      throw new Error(
        `Imports are not supported in motion modules (requested "${specifier}"). Keep modules self-contained.`,
      );
    };
    const factory = new Function(
      "exports",
      "module",
      "require",
      compiled,
    ) as (
      exports: Record<string, unknown>,
      module: { exports: unknown },
      require: (specifier: string) => never,
    ) => void;
    factory(exportsObject, moduleObject, deniedRequire);

    const exported = moduleObject.exports;
    const holder =
      exported !== null &&
      (typeof exported === "object" || typeof exported === "function")
        ? (exported as Record<string, unknown>)
        : undefined;

    const candidates: unknown[] = [
      holder?.render,
      exportsObject.render,
      typeof exported === "function" ? exported : undefined,
      holder?.default,
      exportsObject.default,
    ];
    const render = candidates.find(
      (candidate): candidate is MotionRenderFn =>
        typeof candidate === "function",
    );

    if (!render) {
      return failedCompile(
        source,
        id,
        'Motion module must export a function named "render" (e.g. `export function render(ctx, state) { ... }`).',
        compiled,
      );
    }

    const module: MotionRenderModule = {
      id,
      source,
      compiled,
      ok: true,
      error: null,
      render,
    };
    return { ok: true, module, error: null };
  } catch (error) {
    return failedCompile(
      source,
      id,
      `Module load error: ${formatError(error)}`,
      compiled,
    );
  }
}

/**
 * Transpile a TypeScript motion module and extract its `render` export.
 *
 * Never throws: syntax errors, top-level runtime errors and missing `render`
 * exports are returned as an error-flagged module. Results are cached by source
 * so live hot-reload frames do not re-transpile unchanged code.
 */
export function compileMotionSource(
  source: string,
  id = "motion",
): MotionCompileResult {
  const cached = compileCache.get(source);
  if (cached) return cached;

  const result = buildCompileResult(source, id);
  compileCache.set(source, result);
  if (compileCache.size > MAX_COMPILE_CACHE_ENTRIES) {
    const oldest = compileCache.keys().next();
    if (!oldest.done) compileCache.delete(oldest.value);
  }
  return result;
}

/** Convenience wrapper returning the (possibly error-flagged) module object. */
export function createMotionModule(
  source: string,
  id = "motion",
): MotionRenderModule {
  return compileMotionSource(source, id).module;
}

/** Drop cached compilations (useful for tests or forced hot reloads). */
export function clearMotionCompileCache(): void {
  compileCache.clear();
}

function isCompileResult(input: MotionModuleInput): input is MotionCompileResult {
  return (
    typeof input === "object" &&
    input !== null &&
    "module" in input &&
    typeof (input as { module?: unknown }).module === "object" &&
    (input as { module?: unknown }).module !== null
  );
}

function resolveModule(input: MotionModuleInput): MotionRenderModule {
  if (typeof input === "string") return compileMotionSource(input).module;
  if (isCompileResult(input)) return input.module;
  return input;
}

function wrapErrorLines(
  ctx: CanvasRenderingContext2D,
  text: string,
  maxWidth: number,
  maxLines: number,
): string[] {
  const fits = (candidate: string): boolean => {
    if (typeof ctx.measureText === "function") {
      try {
        const metrics = ctx.measureText(candidate);
        if (
          metrics &&
          typeof metrics.width === "number" &&
          Number.isFinite(metrics.width)
        ) {
          return metrics.width <= maxWidth;
        }
      } catch {
        // fall through to length estimate
      }
    }
    return candidate.length * 9 <= maxWidth;
  };

  const lines: string[] = [];
  const paragraphs = text.split(/\r?\n/);
  for (const paragraph of paragraphs) {
    const words = paragraph.split(/\s+/).filter(Boolean);
    if (words.length === 0) {
      lines.push("");
      continue;
    }
    let current = "";
    for (const word of words) {
      const next = current ? `${current} ${word}` : word;
      if (!current || fits(next)) {
        current = next;
      } else {
        lines.push(current);
        current = word;
      }
    }
    if (current) lines.push(current);
  }

  if (lines.length === 0) return [""];
  if (lines.length <= maxLines) return lines;

  const trimmed = lines.slice(0, maxLines);
  const lastLine = trimmed[maxLines - 1];
  trimmed[maxLines - 1] = `${lastLine.slice(0, Math.max(1, lastLine.length - 1))}…`;
  return trimmed;
}

/**
 * Draw an inline diagnostic box for a failed motion module. Uses only basic
 * Canvas2D calls and always restores context state; never throws.
 */
export function drawMotionErrorBadge(
  ctx: CanvasRenderingContext2D,
  message: string,
  width: number,
  height: number,
): void {
  const w = Number.isFinite(width) && width > 0 ? width : 1920;
  const h = Number.isFinite(height) && height > 0 ? height : 1080;
  const scale = Math.max(0.7, Math.min(w, h) / 1080);
  const margin = Math.round(36 * scale);
  const padding = Math.round(24 * scale);
  const headerSize = Math.max(12, Math.round(15 * scale));
  const fontSize = Math.max(14, Math.round(21 * scale));
  const lineHeight = Math.round(fontSize * 1.4);
  const boxWidth = Math.max(260 * scale, Math.min(w - margin * 2, 1120 * scale));
  const text =
    typeof message === "string" && message.trim().length > 0
      ? message.trim()
      : "Unknown motion error";

  let saved = false;
  try {
    ctx.save();
    saved = true;

    ctx.font = `500 ${fontSize}px "JetBrains Mono", ui-monospace, monospace`;
    const lines = wrapErrorLines(ctx, text, boxWidth - padding * 2, 3);
    const headerHeight = Math.round(headerSize * 1.9);
    const boxHeight = padding * 2 + headerHeight + lines.length * lineHeight;
    const x = margin;
    const y = Math.max(margin, h - margin - boxHeight);

    ctx.globalAlpha = 0.95;
    ctx.fillStyle = "#12161C";
    ctx.fillRect(x, y, boxWidth, boxHeight);
    ctx.globalAlpha = 1;
    ctx.strokeStyle = "#EF4444";
    ctx.lineWidth = Math.max(1, Math.round(2 * scale));
    ctx.strokeRect(x, y, boxWidth, boxHeight);

    // Red accent stripe on the left edge.
    ctx.fillStyle = "#EF4444";
    ctx.fillRect(x, y, Math.max(4, Math.round(6 * scale)), boxHeight);

    ctx.textAlign = "left";
    ctx.textBaseline = "top";
    ctx.fillStyle = "#F59E0B";
    ctx.font = `700 ${headerSize}px "Inter", system-ui, sans-serif`;
    ctx.fillText("MOTION ERROR", x + padding, y + Math.round(padding * 0.8));

    ctx.fillStyle = "#F8FAFC";
    ctx.font = `500 ${fontSize}px "JetBrains Mono", ui-monospace, monospace`;
    const textStartY = y + Math.round(padding * 0.8) + headerHeight;
    for (let i = 0; i < lines.length; i += 1) {
      ctx.fillText(lines[i], x + padding, textStartY + i * lineHeight);
    }
  } catch {
    // Diagnostic rendering must never break the preview loop.
  } finally {
    if (saved) {
      try {
        ctx.restore();
      } catch {
        // Ignore a broken context.
      }
    }
  }
}

function safeDrawErrorBadge(
  ctx: CanvasRenderingContext2D,
  message: string,
  state: MotionRenderState,
): void {
  try {
    drawMotionErrorBadge(ctx, message, state.width, state.height);
  } catch {
    // Never throw out of the runner.
  }
}

/**
 * Execute a motion module's `render(ctx, state)` inside a balanced
 * `ctx.save()` / `ctx.restore()` wrapper. Compile errors, missing exports and
 * runtime exceptions are caught and rendered as an inline diagnostic badge.
 *
 * Accepts a raw TypeScript source string, a compiled module, or the result of
 * `compileMotionSource`. Never throws.
 */
export function renderMotion(
  ctx: CanvasRenderingContext2D,
  moduleOrSource: MotionModuleInput,
  state: MotionRenderState,
): MotionRenderOutcome {
  let module: MotionRenderModule;
  try {
    module = resolveModule(moduleOrSource);
  } catch (error) {
    const message = `Failed to resolve motion module: ${formatError(error)}`;
    safeDrawErrorBadge(ctx, message, state);
    return { ok: false, error: message };
  }

  let failure: string | null = module.ok
    ? null
    : (module.error ?? "Unknown motion compile error");
  const render = module.render;
  if (!failure && !render) {
    failure =
      'Motion module is missing a "render" export (expected `export function render(ctx, state)`).';
  }

  if (!failure && render) {
    let saved = false;
    try {
      ctx.save();
      saved = true;
      render(ctx, state);
    } catch (error) {
      failure = `Runtime error in render(): ${formatError(error)}`;
    } finally {
      if (saved) {
        try {
          ctx.restore();
        } catch {
          // A broken context must never crash the preview.
        }
      }
    }
  }

  if (failure) {
    safeDrawErrorBadge(ctx, failure, state);
    return { ok: false, error: failure };
  }
  return { ok: true, error: null };
}

/**
 * Alias with the module/source argument first, matching `(module, ctx, state)`
 * call sites. Delegates to {@link renderMotion}.
 */
export function renderMotionModule(
  moduleOrSource: MotionModuleInput,
  ctx: CanvasRenderingContext2D,
  state: MotionRenderState,
): MotionRenderOutcome {
  return renderMotion(ctx, moduleOrSource, state);
}
