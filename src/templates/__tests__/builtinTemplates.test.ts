import { beforeEach, describe, expect, it } from "vitest";
import {
  clearMotionCompileCache,
  compileMotionSource,
  renderMotion,
  type MotionRenderState,
} from "../../engine/motionRunner";
import type { TemplateMeta } from "../../types/project";
import {
  BUILTIN_TEMPLATES,
  findBuiltinTemplate,
  getBuiltinTemplate,
  getTemplateDefaultProps,
} from "../builtinTemplates";
import {
  AGENT_GUIDE_TEMPLATE,
  formatTemplateCatalog,
  generateAgentGuide,
} from "../agentGuide";

interface RecordedCall {
  method: string;
  args: unknown[];
}

interface MockCanvasContext extends CanvasRenderingContext2D {
  calls: RecordedCall[];
  saveCount: number;
  restoreCount: number;
  count(method: string): number;
  texts(): string[];
}

function createMockContext(): MockCanvasContext {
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

  return ctx as unknown as MockCanvasContext;
}

function makeState(overrides: Partial<MotionRenderState> = {}): MotionRenderState {
  return {
    width: 1920,
    height: 1080,
    time: 0,
    duration: 4,
    progress: 0.5,
    props: {},
    ...overrides,
  };
}

const EXPECTED_IDS = [
  "kinetic-lower-third",
  "caption-pop",
  "metric-counter",
  "title-reveal",
  "callout-badge",
  "broll-frame",
] as const;

describe("built-in motion templates metadata", () => {
  it("exports all six templates with unique ids and complete metadata", () => {
    expect(BUILTIN_TEMPLATES).toHaveLength(6);
    expect(BUILTIN_TEMPLATES.map((template) => template.id).sort()).toEqual(
      [...EXPECTED_IDS].sort(),
    );

    for (const template of BUILTIN_TEMPLATES) {
      expect(template.name.length).toBeGreaterThan(0);
      expect(template.description.length).toBeGreaterThan(0);
      expect(template.category).toBeTruthy();
      expect(template.defaultDuration).toBeGreaterThan(0);
      expect(template.modulePath).toBe(`motion/${template.id}.ts`);
      expect(template.source).toContain("export function render");
      expect(template.source).toContain("ctx");
      expect(template.propSchema.length).toBeGreaterThan(0);
      expect(template.tags?.length ?? 0).toBeGreaterThan(0);
    }
  });

  it("declares valid prop schemas with unique keys and matching defaults", () => {
    for (const template of BUILTIN_TEMPLATES) {
      const keys = new Set<string>();
      for (const field of template.propSchema) {
        expect(field.key).toBeTruthy();
        expect(field.label).toBeTruthy();
        expect(keys.has(field.key)).toBe(false);
        keys.add(field.key);
        if (field.type === "number") {
          expect(typeof field.defaultValue).toBe("number");
        } else {
          expect(typeof field.defaultValue).toBe("string");
        }
        if (field.type === "select") {
          expect(field.options).toBeDefined();
          expect(field.options).toContain(field.defaultValue);
        }
      }
    }
  });

  it("provides lookup and default-prop helpers", () => {
    const metric = getBuiltinTemplate("metric-counter");
    expect(metric?.name).toBe("Metric Counter");
    expect(findBuiltinTemplate("caption-pop")?.id).toBe("caption-pop");
    expect(getBuiltinTemplate("missing-template")).toBeUndefined();

    const defaults = getTemplateDefaultProps("metric-counter");
    expect(defaults.targetValue).toBe(128400);
    expect(defaults.accentColor).toBe("#38BDF8");
    expect(Object.keys(defaults).sort()).toEqual(
      metric!.propSchema.map((field) => field.key).sort(),
    );
    expect(getTemplateDefaultProps("missing-template")).toEqual({});
  });
});

describe("built-in motion templates rendering", () => {
  beforeEach(() => {
    clearMotionCompileCache();
  });

  it("compiles all six templates to modules with a render function", () => {
    for (const template of BUILTIN_TEMPLATES) {
      const result = compileMotionSource(template.source, template.modulePath);
      expect(result.ok, `${template.id} failed to compile: ${result.error}`).toBe(
        true,
      );
      expect(result.module.render).toBeTypeOf("function");
      expect(result.error).toBeNull();
    }
  });

  it("renders every template at progress 0, 0.5 and 1.0 with meaningful draw calls", () => {
    for (const template of BUILTIN_TEMPLATES) {
      const result = compileMotionSource(template.source, template.modulePath);
      expect(result.ok).toBe(true);

      for (const progress of [0, 0.5, 1]) {
        const ctx = createMockContext();
        const state = makeState({
          progress,
          time: progress * template.defaultDuration,
          duration: template.defaultDuration,
        });
        const outcome = renderMotion(ctx, result, state);

        expect(
          outcome.ok,
          `${template.id}@${progress} failed: ${outcome.error}`,
        ).toBe(true);
        expect(outcome.error).toBeNull();
        expect(ctx.saveCount).toBeGreaterThan(0);
        expect(ctx.saveCount).toBe(ctx.restoreCount);
        expect(ctx.calls.length).toBeGreaterThan(15);
        expect(ctx.texts().length).toBeGreaterThan(0);
        expect(ctx.texts().some((text) => text.includes("MOTION ERROR"))).toBe(
          false,
        );
        expect(
          ctx.count("fill") +
            ctx.count("fillRect") +
            ctx.count("stroke") +
            ctx.count("strokeRect"),
        ).toBeGreaterThan(2);
      }
    }
  });

  it("renders deterministically for identical inputs", () => {
    for (const template of BUILTIN_TEMPLATES) {
      const result = compileMotionSource(template.source, template.modulePath);
      const state = makeState({
        progress: 0.42,
        time: 1.25,
        duration: template.defaultDuration,
        props: getTemplateDefaultProps(template),
      });
      const ctxA = createMockContext();
      const ctxB = createMockContext();
      expect(renderMotion(ctxA, result, state).ok).toBe(true);
      expect(renderMotion(ctxB, result, state).ok).toBe(true);
      expect(ctxA.calls).toEqual(ctxB.calls);
    }
  });

  it("handles portrait and square project dimensions", () => {
    for (const template of BUILTIN_TEMPLATES) {
      for (const [width, height] of [
        [1080, 1920],
        [1080, 1080],
      ]) {
        const ctx = createMockContext();
        const outcome = renderMotion(
          ctx,
          template.source,
          makeState({ width, height, progress: 0.5 }),
        );
        expect(outcome.ok, `${template.id} at ${width}x${height}`).toBe(true);
        expect(ctx.saveCount).toBe(ctx.restoreCount);
        expect(ctx.texts().length).toBeGreaterThan(0);
      }
    }
  });

  it("respects prop overrides in every template", () => {
    const expectations: Record<
      string,
      { props: Record<string, string | number | boolean>; expected: string[] }
    > = {
      "kinetic-lower-third": {
        props: { title: "Custom Lower Third", label: "Live" },
        expected: ["Custom Lower Third", "LIVE"],
      },
      "caption-pop": {
        props: { text: "Ship faster today", emphasis: "faster" },
        expected: ["faster", "today"],
      },
      "metric-counter": {
        props: { targetValue: 2500, suffix: "", trend: -4.5 },
        expected: ["2,500", "4.5%"],
      },
      "title-reveal": {
        props: { title: "CUSTOM TITLE", subtitle: "CUSTOM SUBTITLE" },
        expected: ["CUSTOM TITLE", "CUSTOM SUBTITLE"],
      },
      "callout-badge": {
        props: { label: "HOT", value: "8K RAW" },
        expected: ["HOT", "8K RAW"],
      },
      "broll-frame": {
        props: { label: "PIP" },
        expected: ["PIP"],
      },
    };

    for (const template of BUILTIN_TEMPLATES) {
      const expectation = expectations[template.id];
      expect(expectation).toBeDefined();
      const ctx = createMockContext();
      const outcome = renderMotion(
        ctx,
        template.source,
        makeState({ progress: 1, props: expectation.props }),
      );
      expect(outcome.ok, `${template.id}: ${outcome.error}`).toBe(true);
      const joined = ctx.texts().join(" ");
      for (const expected of expectation.expected) {
        expect(joined, `${template.id} should draw "${expected}"`).toContain(
          expected,
        );
      }
    }
  });

  it("animates progress rather than drawing a static frame", () => {
    for (const template of BUILTIN_TEMPLATES) {
      const startCtx = createMockContext();
      const endCtx = createMockContext();
      expect(
        renderMotion(startCtx, template.source, makeState({ progress: 0 })).ok,
      ).toBe(true);
      expect(
        renderMotion(endCtx, template.source, makeState({ progress: 1 })).ok,
      ).toBe(true);
      expect(endCtx.calls).not.toEqual(startCtx.calls);
    }
  });

  it("keeps template sources robust without optional canvas helpers", () => {
    // Templates must not require roundRect/createLinearGradient or any
    // non-standard Canvas2D API. Render with a minimal basic context.
    for (const template of BUILTIN_TEMPLATES) {
      const calls: string[] = [];
      let depth = 0;
      let minDepth = 0;
      const minimal: Record<string, unknown> = {
        fillStyle: "",
        strokeStyle: "",
        lineWidth: 1,
        lineCap: "butt",
        lineJoin: "miter",
        font: "",
        textAlign: "left",
        textBaseline: "alphabetic",
        globalAlpha: 1,
        shadowColor: "",
        shadowBlur: 0,
        shadowOffsetX: 0,
        shadowOffsetY: 0,
        save() {
          depth += 1;
          calls.push("save");
        },
        restore() {
          depth -= 1;
          minDepth = Math.min(minDepth, depth);
          calls.push("restore");
        },
        beginPath() {
          calls.push("beginPath");
        },
        closePath() {
          calls.push("closePath");
        },
        moveTo() {},
        lineTo() {},
        quadraticCurveTo() {},
        arc() {},
        rect() {},
        clip() {},
        fill() {
          calls.push("fill");
        },
        stroke() {
          calls.push("stroke");
        },
        fillRect() {
          calls.push("fillRect");
        },
        strokeRect() {},
        fillText() {
          calls.push("fillText");
        },
        translate() {},
        scale() {},
      };
      const outcome = renderMotion(
        minimal as unknown as CanvasRenderingContext2D,
        template.source,
        makeState({ progress: 0.5 }),
      );
      expect(outcome.ok, `${template.id}: ${outcome.error}`).toBe(true);
      expect(depth).toBe(0);
      expect(minDepth).toBeLessThanOrEqual(0);
      expect(calls).toContain("fillText");
    }
  });
});

describe("agent guide generator", () => {
  it("includes project name, folder layout, project.json rules, render contract and keyframes", () => {
    const guide = generateAgentGuide("My Demo Project");
    expect(guide).toContain("My Demo Project");
    expect(guide).not.toContain("{{project_name}}");
    expect(guide).toContain("project.json");
    expect(guide).toContain(".ai-editor/AGENT_GUIDE.md");
    expect(guide).toContain(".ai-editor/skills/cutcode-video-editor/SKILL.md");
    expect(guide).toContain("motion/");
    expect(guide).toContain("export function render");
    expect(guide).toContain("MotionRenderState");
    for (const field of [
      "width",
      "height",
      "time",
      "duration",
      "progress",
      "props",
    ]) {
      expect(guide).toContain(field);
    }
    expect(guide).toContain("motion_gfx");
    expect(guide).toContain("Keyframes");
    expect(guide).toContain("prop.<key>");
    expect(guide).toContain("easeInOut");
    expect(guide).toContain("spring");
  });

  it("lists all six built-in template ids and metadata", () => {
    const guide = generateAgentGuide("Template Showcase");
    for (const template of BUILTIN_TEMPLATES) {
      expect(guide).toContain(template.id);
      expect(guide).toContain(template.name);
      expect(guide).toContain(template.modulePath);
    }
    expect(AGENT_GUIDE_TEMPLATE).toContain("{{project_name}}");
    for (const id of EXPECTED_IDS) {
      expect(AGENT_GUIDE_TEMPLATE).toContain(id);
    }
  });

  it("supports custom template catalogs and safe fallback names", () => {
    const custom = generateAgentGuide("   ", {
      templates: [
        {
          id: "custom-wipe",
          name: "Custom Wipe",
          description: "A custom template",
          category: "Transitions",
          defaultDuration: 2,
          modulePath: "motion/custom-wipe.ts",
          propSchema: [
            { key: "accentColor", label: "Accent", type: "color", defaultValue: "#38BDF8" },
          ],
        } satisfies TemplateMeta,
      ],
    });
    expect(custom).toContain("Untitled Project");
    expect(custom).toContain("custom-wipe");
    expect(custom).toContain("motion/custom-wipe.ts");
    expect(custom).not.toContain("kinetic-lower-third");
    expect(formatTemplateCatalog([])).toContain("No templates");
  });
});
