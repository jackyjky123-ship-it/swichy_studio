import type { TemplateMeta } from "../types/project";
import { BUILTIN_TEMPLATES } from "./builtinTemplates";

export interface AgentGuideOptions {
  /** Templates to list in the catalog; defaults to the six built-ins. */
  templates?: ReadonlyArray<TemplateMeta>;
}

const TEMPLATES_START = "<!-- TEMPLATES:START -->";
const TEMPLATES_END = "<!-- TEMPLATES:END -->";

/**
 * Render a markdown catalog of templates (id, name, category, duration,
 * module path and prop keys).
 */
export function formatTemplateCatalog(
  templates: ReadonlyArray<TemplateMeta> = BUILTIN_TEMPLATES,
): string {
  if (templates.length === 0) return "No templates are registered yet.";
  const lines = [
    "| Template id | Name | Category | Duration | Module path | Props |",
    "| :--- | :--- | :--- | :--- | :--- | :--- |",
  ];
  for (const template of templates) {
    const modulePath = template.modulePath ?? `motion/${template.id}.ts`;
    const category = template.category ?? "General";
    const props =
      template.propSchema
        .map((field) => `\`${field.key}\` (${field.type})`)
        .join(", ") || "—";
    lines.push(
      `| \`${template.id}\` | ${template.name} | ${category} | ${template.defaultDuration}s | \`${modulePath}\` | ${props} |`,
    );
  }
  return lines.join("\n");
}

const DEFAULT_TEMPLATE_CATALOG = formatTemplateCatalog(BUILTIN_TEMPLATES);

/**
 * Markdown template for `.ai-editor/AGENT_GUIDE.md` inside a CutCode Studio
 * project folder. Replace `{{project_name}}` (or call
 * {@link generateAgentGuide}) to produce the final guide.
 */
export const AGENT_GUIDE_TEMPLATE = `# CutCode Studio — AI Agent Guide

Project: **{{project_name}}**

This folder is a **CutCode Studio** project. The desktop studio watches it live:
edits you make to \`project.json\` or \`motion/*.ts\` are streamed straight back into
the running app, and timeline edits made in the app are written back to disk.

## Folder layout

\`\`\`
project.json          Canonical project manifest (camelCase JSON)
motion/               TypeScript motion-graphics modules (one per template)
templates/            Reusable template definitions / assets
assets/a-cut/         Primary camera footage (A-Cut track)
assets/b-cut/         B-roll footage (B-Cut track)
assets/voice/         Voice-over / TTS audio (Voice track)
assets/refs/          Reference videos for AI inspiration
.ai-editor/           Agent metadata (this guide, caches, skill)
.ai-editor/skills/cutcode-video-editor/
                      Bundled AI video-editing skill (SKILL.md + references/)
\`\`\`

This guide is written to \`.ai-editor/AGENT_GUIDE.md\` when the project is created.

## AI editing skill

Before editing a project, read \`.ai-editor/skills/cutcode-video-editor/SKILL.md\`
and load the relevant reference in
\`.ai-editor/skills/cutcode-video-editor/references/\`:

- \`footage-editing.md\` — cut/trim/split/layer footage, audio, captions, and
  matching a reference storyboard.
- \`motion-graphics.md\` — Canvas2D motion-graphics contract, helpers, and recipes.
- \`keyframes.md\` — keyframe schema, easings, timing patterns, and split/trim
  remapping.
- \`templates-and-export.md\` — built-in/custom templates and what the MP4 export
  actually renders.
- \`troubleshooting.md\` — validation checklist and common error fixes.

## project.json rules

- JSON is **camelCase** (\`rootDir\`, \`timelineStart\`, \`sourceIn\`, ...).
- \`track.kind\` is one of \`"motion_gfx"\`, \`"b_cut"\`, \`"a_cut"\`, \`"voice"\`.
- \`clip.kind\` mirrors its track kind. \`clip.trackId\` must reference an existing track.
- Keep \`rootDir\` pointing at this folder and keep existing ids stable.
- Times are seconds (\`f64\`); \`fps\` is a float (23.976 / 29.97 / 59.94 are valid).
- Clip transforms: \`{ "x", "y", "scale", "rotation", "opacity" }\`.
- Motion-graphics clips live on the **\`motion_gfx\`** track. They point at a
  module with \`clip.motionModule\` (e.g. \`"motion/my-module.ts"\`) and
  store template values in \`clip.props\`.
- Template metadata lives in \`project.json\`'s \`templates\` array using
  \`TemplateMeta\`: \`id\`, \`name\`, \`description\`, \`defaultDuration\`,
  \`modulePath\`, \`propSchema\`, \`tags\`.

## Keyframes

- Keyframes live under \`clip.keyframes\`, keyed by property:
  \`"x" | "y" | "scale" | "rotation" | "opacity" | "volume" | "prop.<key>"\`.
- Each property maps to an array of \`{ "id", "time", "value", "easing" }\`.
- \`time\` is in seconds relative to the clip start; \`value\` is a number.
- \`easing\` is one of \`"linear"\`, \`"easeIn"\`, \`"easeOut"\`, \`"easeInOut"\`,
  \`"spring"\`.
- \`prop.<key>\` keyframes animate a template prop declared in \`propSchema\`;
  resolved values are exposed to the module through \`state.props\`.

## Motion module contract

\`\`\`ts
export interface MotionRenderState {
  width: number;     // project width, e.g. 1920
  height: number;    // project height, e.g. 1080
  time: number;      // seconds since the clip started
  duration: number;  // clip duration in seconds
  progress: number;  // 0..1 across the clip
  props: Record<string, string | number | boolean>;
}

export function render(ctx: CanvasRenderingContext2D, state: MotionRenderState): void {
  // Draw in the project coordinate space. The runner handles DPR + scaling.
}
\`\`\`

- Export **\`render\`** as a named export (\`export function render(ctx, state)\` or
  \`export const render = (ctx, state) => ...\`); a missing export or a thrown
  error is shown as an inline diagnostic badge in the preview instead of
  crashing.
- Modules are transpiled from TypeScript at runtime (types are stripped,
  exports become CommonJS); no external imports are required.
- Use \`state.progress\` (or \`state.time\`) for deterministic animation so exports
  match the live preview. Never use \`Math.random()\` for persistent layout.
- Read prop overrides from \`state.props\` with sensible fallbacks matching the
  template's \`propSchema\` defaults.
- Use standard Canvas2D drawing calls; keep each module self-contained.

## Built-in templates

${TEMPLATES_START}
${DEFAULT_TEMPLATE_CATALOG}
${TEMPLATES_END}

Each template id maps to \`motion/<id>.ts\` and can be inserted on the
\`motion_gfx\` track via \`clip.motionModule\`. Copy a template's source into a new
\`motion/*.ts\` file and adjust \`clip.props\` to customise it.

## Workflow tips

- Prefer small, targeted edits and keep the JSON valid after every save.
- The studio writes atomically; if you write \`project.json\` yourself, write a
  temporary file and rename it over the original to avoid partial reads.
- After editing a motion module, touch \`project.json\` (or wait for the app's
  hot-reload poll) to refresh the preview.
- Validate a module quickly by rendering it at \`progress = 0, 0.5, 1.0\`; a
  compile or runtime error will appear as a red "MOTION ERROR" diagnostic badge.
- Export limits: \`motion_gfx\` overlays and static audio \`volume\`/\`fadeIn\`/
  \`fadeOut\` are rendered into the exported MP4; A/B transforms/keyframes and
  \`volume\` keyframes are preview-only. Use a short \`motion_gfx\` overlay for
  exported transitions.
`;

function escapeRegExp(text: string): string {
  return text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

/**
 * Build the `.ai-editor/AGENT_GUIDE.md` content for a project. Mirrors the
 * Rust workspace guide and appends the built-in template catalog.
 */
export function generateAgentGuide(
  projectName: string,
  options: AgentGuideOptions = {},
): string {
  const name =
    typeof projectName === "string" && projectName.trim().length > 0
      ? projectName.trim()
      : "Untitled Project";
  let guide = AGENT_GUIDE_TEMPLATE.replaceAll("{{project_name}}", name);

  if (options.templates) {
    const catalog = `${TEMPLATES_START}\n${formatTemplateCatalog(options.templates)}\n${TEMPLATES_END}`;
    const pattern = new RegExp(
      `${escapeRegExp(TEMPLATES_START)}[\\s\\S]*?${escapeRegExp(TEMPLATES_END)}`,
    );
    guide = guide.replace(pattern, catalog);
  }

  return guide;
}
