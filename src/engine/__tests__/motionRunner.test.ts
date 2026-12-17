import { beforeEach, describe, expect, it } from "vitest";
import {
  clearMotionCompileCache,
  compileMotionSource,
  createMotionModule,
  drawMotionErrorBadge,
  renderMotion,
  renderMotionModule,
  type MotionRenderState,
} from "../motionRunner";

interface RecordedCall {
  method: string;
  args: unknown[];
}

interface MockMotionContext extends CanvasRenderingContext2D {
  calls: RecordedCall[];
  saveCount: number;
  restoreCount: number;
  count(method: string): number;
  texts(): string[];
}

function createMockContext(): MockMotionContext {
  const calls: RecordedCall[] = [];
  let saveCount = 0;
  let restoreCount = 0;
  const record = (method: string, args: unknown[] = []): void => {
    calls.push({ method, args });
  };

  const ctx: Record<string, unknown> = {
    calls,
    get saveCount() {
      return saveCount;
    },
    get restoreCount() {
      return restoreCount;
    },
    count(method: string) {
      return calls.filter((call) => call.method === method).length;
    },
    texts() {
      return calls
        .filter((call) => call.method === "fillText")
        .map((call) => String(call.args[0]));
    },
    fillStyle: "",
    strokeStyle: "",
    lineWidth: 1,
    lineCap: "butt",
    lineJoin: "miter",
    font: "16px sans-serif",
    textAlign: "start",
    textBaseline: "alphabetic",
    globalAlpha: 1,
    shadowColor: "transparent",
    shadowBlur: 0,
    shadowOffsetX: 0,
    shadowOffsetY: 0,
    save() {
      saveCount += 1;
      record("save");
    },
    restore() {
      restoreCount += 1;
      record("restore");
    },
    beginPath() {
      record("beginPath");
    },
    closePath() {
      record("closePath");
    },
    moveTo(x: number, y: number) {
      record("moveTo", [x, y]);
    },
    lineTo(x: number, y: number) {
      record("lineTo", [x, y]);
    },
    quadraticCurveTo(cpx: number, cpy: number, x: number, y: number) {
      record("quadraticCurveTo", [cpx, cpy, x, y]);
    },
    arc(x: number, y: number, radius: number, start: number, end: number) {
      record("arc", [x, y, radius, start, end]);
    },
    rect(x: number, y: number, width: number, height: number) {
      record("rect", [x, y, width, height]);
    },
    clip() {
      record("clip");
    },
    fill() {
      record("fill");
    },
    stroke() {
      record("stroke");
    },
    fillRect(x: number, y: number, width: number, height: number) {
      record("fillRect", [x, y, width, height]);
    },
    strokeRect(x: number, y: number, width: number, height: number) {
      record("strokeRect", [x, y, width, height]);
    },
    clearRect(x: number, y: number, width: number, height: number) {
      record("clearRect", [x, y, width, height]);
    },
    fillText(text: string, x: number, y: number) {
      record("fillText", [text, x, y]);
    },
    measureText(text: string) {
      record("measureText", [text]);
      return { width: String(text).length * 10 } as TextMetrics;
    },
    translate(x: number, y: number) {
      record("translate", [x, y]);
    },
    scale(x: number, y: number) {
      record("scale", [x, y]);
    },
    rotate(angle: number) {
      record("rotate", [angle]);
    },
    setLineDash(segments: number[]) {
      record("setLineDash", [segments]);
    },
    createLinearGradient(x0: number, y0: number, x1: number, y1: number) {
      record("createLinearGradient", [x0, y0, x1, y1]);
      return { addColorStop: () => undefined } as unknown as CanvasGradient;
    },
    createRadialGradient(
      x0: number,
      y0: number,
      r0: number,
      x1: number,
      y1: number,
      r1: number,
    ) {
      record("createRadialGradient", [x0, y0, r0, x1, y1, r1]);
      return { addColorStop: () => undefined } as unknown as CanvasGradient;
    },
  };

  return ctx as unknown as MockMotionContext;
}

function makeState(
  overrides: Partial<MotionRenderState> = {},
): MotionRenderState {
  return {
    width: 1920,
    height: 1080,
    time: 0.5,
    duration: 3,
    progress: 0.5,
    props: {},
    ...overrides,
  };
}

describe("motionRunner compilation", () => {
  beforeEach(() => {
    clearMotionCompileCache();
  });

  it("transpiles TypeScript, strips types, and exports a named function render", () => {
    const source = `
      interface DemoState {
        width: number;
        height: number;
        progress: number;
        props: Record<string, string | number | boolean>;
      }
      export function render(ctx: CanvasRenderingContext2D, state: DemoState): void {
        const label: string = String(state.props.label ?? "default");
        const x: number = state.width / 2;
        ctx.fillRect(x, 10, 100, 50);
        ctx.fillText(label, x, 40);
      }
    `;

    const result = compileMotionSource(source, "valid.ts");
    expect(result.ok).toBe(true);
    if (!result.ok) throw new Error(result.error);
    expect(result.error).toBeNull();
    expect(result.module.ok).toBe(true);
    expect(result.module.error).toBeNull();
    expect(result.module.id).toBe("valid.ts");
    expect(result.module.render).toBeTypeOf("function");
    expect(result.module.compiled).not.toContain("interface DemoState");
    expect(result.module.compiled).not.toContain(": DemoState");

    const ctx = createMockContext();
    const outcome = renderMotion(
      ctx,
      result,
      makeState({ width: 400, height: 300, props: { label: "Hello" } }),
    );

    expect(outcome).toEqual({ ok: true, error: null });
    expect(
      ctx.calls.filter((call) => call.method === "fillRect")[0]?.args,
    ).toEqual([200, 10, 100, 50]);
    expect(ctx.texts()).toContain("Hello");
    expect(ctx.saveCount).toBe(1);
    expect(ctx.restoreCount).toBe(1);
  });

  it("supports const render exports, default exports, and raw source strings", () => {
    const constSource = `
      export const render = (
        ctx: CanvasRenderingContext2D,
        state: { progress: number; props: Record<string, string | number | boolean> },
      ): void => {
        ctx.fillRect(0, 0, state.progress * 100, 10);
        ctx.fillText(String(state.props.mode ?? "const"), 5, 5);
      };
    `;
    const constCtx = createMockContext();
    const constOutcome = renderMotionModule(
      constSource,
      constCtx,
      makeState({ progress: 0.5, props: { mode: "arrow" } }),
    );
    expect(constOutcome.ok).toBe(true);
    expect(
      constCtx.calls.filter((call) => call.method === "fillRect")[0]?.args,
    ).toEqual([0, 0, 50, 10]);
    expect(constCtx.texts()).toContain("arrow");

    const defaultSource = `
      export default function render(ctx: CanvasRenderingContext2D): void {
        ctx.fillText("default", 1, 2);
      }
    `;
    const defaultCtx = createMockContext();
    expect(renderMotion(defaultCtx, defaultSource, makeState()).ok).toBe(true);
    expect(defaultCtx.texts()).toContain("default");
  });

  it("returns an error-flagged module for syntax errors without throwing", () => {
    const source = "export function render(ctx, state) { const x = ; }";
    const result = compileMotionSource(source, "broken.ts");

    expect(result.ok).toBe(false);
    if (result.ok) throw new Error("expected compile failure");
    expect(result.error.length).toBeGreaterThan(0);
    expect(result.error).toContain("Compile error");
    expect(result.module.ok).toBe(false);
    expect(result.module.error).toBe(result.error);
    expect(result.module.render).toBeNull();

    const ctx = createMockContext();
    const outcome = renderMotion(ctx, result, makeState());
    expect(outcome.ok).toBe(false);
    expect(outcome.error).toContain("Compile error");
    expect(ctx.texts().some((text) => text.includes("MOTION ERROR"))).toBe(true);
    expect(ctx.texts().join(" ")).toContain("Compile error");
    expect(ctx.saveCount).toBe(ctx.restoreCount);
    expect(ctx.count("fillRect")).toBeGreaterThan(0);
  });

  it("flags modules that do not export render", () => {
    const result = compileMotionSource(
      "export const answer: number = 42;",
      "no-render.ts",
    );
    expect(result.ok).toBe(false);
    if (result.ok) throw new Error("expected missing render failure");
    expect(result.error).toMatch(/render/i);
    expect(result.module.render).toBeNull();
    expect(result.module.ok).toBe(false);

    const empty = createMotionModule("const x: number = 1;", "empty.ts");
    expect(empty.ok).toBe(false);
    expect(empty.error).toBeTruthy();

    const ctx = createMockContext();
    const outcome = renderMotion(ctx, empty, makeState());
    expect(outcome.ok).toBe(false);
    expect(ctx.texts().some((text) => text.includes("MOTION ERROR"))).toBe(true);
  });

  it("catches module-load runtime errors and disallowed imports", () => {
    const topLevelError = compileMotionSource(
      'throw new Error("top level boom");',
      "top.ts",
    );
    expect(topLevelError.ok).toBe(false);
    if (topLevelError.ok) throw new Error("expected load failure");
    expect(topLevelError.error).toContain("top level boom");
    expect(topLevelError.module.render).toBeNull();

    const importError = compileMotionSource(
      'import leftPad from "left-pad"; export function render() { return leftPad; }',
      "imports.ts",
    );
    expect(importError.ok).toBe(false);
    if (importError.ok) throw new Error("expected import failure");
    expect(importError.error).toMatch(/Imports are not supported/);
  });

  it("recompiles changed source and caches unchanged source (hot reload)", () => {
    const v1 =
      'export function render(ctx: CanvasRenderingContext2D): void { ctx.fillText("v1", 10, 10); }';
    const v2 =
      'export function render(ctx: CanvasRenderingContext2D): void { ctx.fillText("v2", 10, 10); }';

    const first = compileMotionSource(v1, "live.ts");
    const firstAgain = compileMotionSource(v1, "live.ts");
    expect(firstAgain).toBe(first);

    const second = compileMotionSource(v2, "live.ts");
    expect(second).not.toBe(first);
    expect(second.ok).toBe(true);

    const ctx1 = createMockContext();
    const ctx2 = createMockContext();
    renderMotion(ctx1, first, makeState());
    renderMotion(ctx2, second, makeState());
    expect(ctx1.texts()).toContain("v1");
    expect(ctx2.texts()).toContain("v2");

    clearMotionCompileCache();
    const reloaded = compileMotionSource(v1, "live.ts");
    expect(reloaded).not.toBe(first);
    expect(reloaded.ok).toBe(true);
  });
});

describe("motionRunner runtime isolation", () => {
  beforeEach(() => {
    clearMotionCompileCache();
  });

  it("catches runtime throws, always restores the context, and draws the error badge", () => {
    const source = `
      export function render(ctx: CanvasRenderingContext2D): void {
        ctx.fillText("before crash", 1, 2);
        throw new Error("render exploded");
      }
    `;
    const module = compileMotionSource(source, "crash.ts");
    expect(module.ok).toBe(true);

    const ctx = createMockContext();
    let outcome: ReturnType<typeof renderMotion> | undefined;
    expect(() => {
      outcome = renderMotion(ctx, module, makeState());
    }).not.toThrow();

    expect(outcome?.ok).toBe(false);
    expect(outcome?.error).toContain("render exploded");
    // One save/restore pair from the wrapper and one from the error badge.
    expect(ctx.saveCount).toBe(2);
    expect(ctx.restoreCount).toBe(2);

    const methods = ctx.calls.map((call) => call.method);
    const wrapperRestoreIndex = methods.indexOf("restore");
    const badgeFirstFillRect = ctx.calls.findIndex(
      (call) =>
        call.method === "fillRect" &&
        call.args.length === 4 &&
        typeof call.args[3] === "number" &&
        (call.args[3] as number) > 50,
    );
    expect(wrapperRestoreIndex).toBeGreaterThan(-1);
    expect(badgeFirstFillRect).toBeGreaterThan(wrapperRestoreIndex);
    expect(ctx.texts().some((text) => text.includes("MOTION ERROR"))).toBe(true);
    expect(ctx.texts().join(" ")).toContain("render exploded");
  });

  it("renders successfully without touching the context beyond save/restore when render is empty", () => {
    const ctx = createMockContext();
    const outcome = renderMotion(
      ctx,
      "export function render(ctx: CanvasRenderingContext2D): void {}",
      makeState(),
    );
    expect(outcome).toEqual({ ok: true, error: null });
    expect(ctx.calls.map((call) => call.method)).toEqual(["save", "restore"]);
  });

  it("draws the diagnostic badge directly and never throws", () => {
    const ctx = createMockContext();
    expect(() => drawMotionErrorBadge(ctx, "boom bad code", 800, 600)).not.toThrow();
    expect(ctx.count("strokeRect")).toBeGreaterThan(0);
    expect(ctx.count("fillRect")).toBeGreaterThan(0);
    expect(ctx.texts().some((text) => text.includes("MOTION ERROR"))).toBe(true);
    expect(ctx.texts().join(" ")).toContain("boom bad code");
    expect(ctx.saveCount).toBe(1);
    expect(ctx.restoreCount).toBe(1);

    // Even a missing message or context method should not throw.
    const broken = {
      save() {},
      restore() {},
    } as unknown as CanvasRenderingContext2D;
    expect(() => drawMotionErrorBadge(broken, "", 0, 0)).not.toThrow();
  });

  it("handles runtime errors thrown by helper functions inside render", () => {
    const source = `
      function explode(): never {
        throw new TypeError("helper failed");
      }
      export function render(ctx: CanvasRenderingContext2D): void {
        ctx.fillText("unreachable", 0, 0);
        explode();
      }
    `;
    const ctx = createMockContext();
    const outcome = renderMotion(ctx, source, makeState());
    expect(outcome.ok).toBe(false);
    expect(outcome.error).toContain("helper failed");
    expect(ctx.saveCount).toBe(ctx.restoreCount);
    expect(ctx.texts().some((text) => text.includes("MOTION ERROR"))).toBe(true);
  });
});
