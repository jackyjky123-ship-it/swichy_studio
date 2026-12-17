import type {
  PropSchemaField,
  PropValue,
  TemplateMeta,
} from "../types/project";

/** A built-in template: canonical metadata plus its self-contained TS source. */
export interface BuiltinTemplate extends TemplateMeta {
  id: string;
  name: string;
  description: string;
  category: string;
  defaultDuration: number;
  modulePath: string;
  source: string;
  propSchema: PropSchemaField[];
  tags: string[];
}

const KINETIC_LOWER_THIRD_SOURCE = `export function render(
  ctx: CanvasRenderingContext2D,
  state: {
    width: number;
    height: number;
    time: number;
    duration: number;
    progress: number;
    props: Record<string, string | number | boolean>;
  }
): void {
  const w = Number(state.width) || 1920;
  const h = Number(state.height) || 1080;
  const p = Math.max(0, Math.min(1, Number(state.progress) || 0));
  const props = state.props || {};
  const title =
    typeof props.title === "string" && props.title.trim()
      ? props.title
      : "CutCode Studio";
  const subtitle =
    typeof props.subtitle === "string" && props.subtitle.trim()
      ? props.subtitle
      : "AI-native motion graphics, rendered live";
  const label =
    typeof props.label === "string" && props.label.trim()
      ? props.label
      : "Motion GFX";
  const accent =
    typeof props.accentColor === "string" && props.accentColor.trim()
      ? props.accentColor
      : "#38BDF8";
  const u = Math.min(w / 1920, h / 1080);

  const easeOut = (v: number): number => {
    const t = Math.max(0, Math.min(1, v));
    return 1 - Math.pow(1 - t, 3);
  };
  const measure = (text: string, size: number): number => {
    try {
      if (typeof ctx.measureText === "function") {
        const metrics = ctx.measureText(text);
        if (
          metrics &&
          typeof metrics.width === "number" &&
          Number.isFinite(metrics.width) &&
          metrics.width > 0
        ) {
          return metrics.width;
        }
      }
    } catch {
      // fall back to estimate
    }
    return text.length * size * 0.58;
  };

  const enter = easeOut(p / 0.28);
  const titleReveal = easeOut((p - 0.08) / 0.3);
  const subtitleReveal = easeOut((p - 0.2) / 0.32);
  const exit = p > 0.9 ? 1 - easeOut((p - 0.9) / 0.1) : 1;
  const alpha = Math.max(
    0,
    Math.min(1, (0.18 + 0.82 * enter) * (0.35 + 0.65 * exit))
  );

  const panelW = Math.min(840 * u, w * 0.66);
  const panelH = 178 * u;
  const marginX = 96 * u;
  const baseY = h - 120 * u - panelH;
  const slide = (1 - enter) * -72 * u;

  ctx.save();
  ctx.globalAlpha = alpha;
  ctx.translate(slide, 0);

  ctx.shadowColor = "rgba(0, 0, 0, 0.55)";
  ctx.shadowBlur = 36 * u;
  ctx.shadowOffsetY = 12 * u;
  ctx.fillStyle = "rgba(18, 22, 28, 0.92)";
  roundedRect(ctx, marginX, baseY, panelW, panelH, 18 * u);
  ctx.fill();
  ctx.shadowColor = "transparent";
  ctx.shadowBlur = 0;
  ctx.shadowOffsetY = 0;

  ctx.strokeStyle = "rgba(255, 255, 255, 0.08)";
  ctx.lineWidth = Math.max(1, 2 * u);
  roundedRect(ctx, marginX, baseY, panelW, panelH, 18 * u);
  ctx.stroke();

  // Accent bar grows with the reveal.
  const barH = panelH * (0.28 + 0.72 * enter);
  const barW = 10 * u;
  ctx.fillStyle = accent;
  ctx.shadowColor = accent;
  ctx.shadowBlur = 22 * u;
  roundedRect(
    ctx,
    marginX + 22 * u,
    baseY + (panelH - barH) / 2,
    barW,
    barH,
    barW / 2
  );
  ctx.fill();
  ctx.shadowBlur = 0;
  ctx.shadowColor = "transparent";

  const chipX = marginX + 48 * u;
  const chipY = baseY + 26 * u;
  const chipText = label.toUpperCase();
  const chipFont = Math.max(10, Math.round(14 * u));
  ctx.font = "700 " + chipFont + 'px "Inter", system-ui, sans-serif';
  const chipW = Math.max(96 * u, measure(chipText, chipFont) + 28 * u);

  ctx.globalAlpha = alpha * Math.max(0.15, enter);
  ctx.fillStyle = accent;
  roundedRect(ctx, chipX, chipY, chipW, 28 * u, 14 * u);
  ctx.fill();
  ctx.fillStyle = "#0B0D10";
  ctx.textAlign = "left";
  ctx.textBaseline = "middle";
  ctx.fillText(chipText, chipX + 14 * u, chipY + 15 * u);

  const titleFont = Math.max(18, Math.round(48 * u));
  ctx.globalAlpha = alpha * titleReveal;
  ctx.textBaseline = "alphabetic";
  ctx.fillStyle = "#F8FAFC";
  ctx.font = "700 " + titleFont + 'px "Inter", system-ui, sans-serif';
  ctx.fillText(title, chipX, baseY + 104 * u);

  const subtitleFont = Math.max(12, Math.round(22 * u));
  ctx.globalAlpha = alpha * subtitleReveal;
  ctx.fillStyle = "rgba(226, 232, 240, 0.78)";
  ctx.font = "500 " + subtitleFont + 'px "Inter", system-ui, sans-serif';
  ctx.fillText(subtitle, chipX, baseY + 142 * u);

  // Sweeping underline accent.
  const lineW = Math.max(0, (panelW - 72 * u) * easeOut((p - 0.15) / 0.5));
  ctx.globalAlpha = alpha * 0.85;
  ctx.fillStyle = accent;
  ctx.fillRect(chipX, baseY + panelH - 14 * u, lineW, 3 * u);

  ctx.restore();
}

function roundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  width: number,
  height: number,
  radius: number
): void {
  const r = Math.max(0, Math.min(radius, width / 2, height / 2));
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + width - r, y);
  ctx.quadraticCurveTo(x + width, y, x + width, y + r);
  ctx.lineTo(x + width, y + height - r);
  ctx.quadraticCurveTo(x + width, y + height, x + width - r, y + height);
  ctx.lineTo(x + r, y + height);
  ctx.quadraticCurveTo(x, y + height, x, y + height - r);
  ctx.lineTo(x, y + r);
  ctx.quadraticCurveTo(x, y, x + r, y);
  ctx.closePath();
}`;

const CAPTION_POP_SOURCE = `export function render(
  ctx: CanvasRenderingContext2D,
  state: {
    width: number;
    height: number;
    time: number;
    duration: number;
    progress: number;
    props: Record<string, string | number | boolean>;
  }
): void {
  const w = Number(state.width) || 1920;
  const h = Number(state.height) || 1080;
  const p = Math.max(0, Math.min(1, Number(state.progress) || 0));
  const props = state.props || {};
  const text =
    typeof props.text === "string" && props.text.trim()
      ? props.text
      : "This changes everything";
  const emphasis =
    typeof props.emphasis === "string" ? props.emphasis.trim().toLowerCase() : "everything";
  const accent =
    typeof props.accentColor === "string" && props.accentColor.trim()
      ? props.accentColor
      : "#F59E0B";
  const bg =
    typeof props.backgroundColor === "string" && props.backgroundColor.trim()
      ? props.backgroundColor
      : "#0B0D10";
  const ink =
    typeof props.textColor === "string" && props.textColor.trim()
      ? props.textColor
      : "#FFFFFF";
  const u = Math.min(w / 1920, h / 1080);

  const words = text.split(" ").filter((word: string) => word.length > 0);
  if (words.length === 0) return;

  const easeOut = (v: number): number => {
    const t = Math.max(0, Math.min(1, v));
    return 1 - Math.pow(1 - t, 3);
  };
  const measure = (value: string, size: number): number => {
    try {
      if (typeof ctx.measureText === "function") {
        const metrics = ctx.measureText(value);
        if (
          metrics &&
          typeof metrics.width === "number" &&
          Number.isFinite(metrics.width) &&
          metrics.width > 0
        ) {
          return metrics.width;
        }
      }
    } catch {
      // fall back to estimate
    }
    return value.length * size * 0.58;
  };

  const maxTextWidth = w * 0.78;
  const gap = 13 * u;
  const emphasisPad = 14 * u;
  const hasEmphasis = emphasis.length > 0;
  let fontSize = 56 * u;
  let widths: number[] = [];

  const computeLayout = (size: number): { widths: number[]; total: number } => {
    ctx.font = "800 " + Math.round(size) + 'px "Inter", system-ui, sans-serif';
    const measured = words.map((word: string) => measure(word, size));
    let total = measured.reduce((sum: number, value: number) => sum + value, 0);
    total += gap * Math.max(0, words.length - 1);
    if (hasEmphasis) total += emphasisPad;
    return { widths: measured, total: total };
  };

  let layout = computeLayout(fontSize);
  if (layout.total > maxTextWidth) {
    fontSize = Math.max(20 * u, fontSize * (maxTextWidth / layout.total));
    layout = computeLayout(fontSize);
  }
  widths = layout.widths;
  const totalWidth = layout.total;

  const pop = easeOut(p / 0.28);
  const exit = p > 0.92 ? 1 - easeOut((p - 0.92) / 0.08) : 1;
  const alpha = Math.max(0, Math.min(1, (0.2 + 0.8 * pop) * (0.25 + 0.75 * exit)));
  const scale = 0.88 + 0.12 * pop;

  const padX = 34 * u;
  const pillW = Math.min(w * 0.9, totalWidth + padX * 2);
  const pillH = fontSize * 1.74;
  const pillX = (w - pillW) / 2;
  const pillY = h - h * 0.14 - pillH;
  const centerX = w / 2;
  const centerY = pillY + pillH / 2;

  ctx.save();
  ctx.globalAlpha = alpha;
  ctx.translate(centerX, centerY);
  ctx.scale(scale, scale);
  ctx.translate(-centerX, -centerY);

  ctx.shadowColor = "rgba(0, 0, 0, 0.5)";
  ctx.shadowBlur = 28 * u;
  ctx.shadowOffsetY = 10 * u;
  ctx.fillStyle = bg;
  roundedRect(ctx, pillX, pillY, pillW, pillH, pillH / 2);
  ctx.fill();
  ctx.shadowColor = "transparent";
  ctx.shadowBlur = 0;
  ctx.shadowOffsetY = 0;

  ctx.strokeStyle = "rgba(255, 255, 255, 0.14)";
  ctx.lineWidth = Math.max(1, 2 * u);
  roundedRect(ctx, pillX, pillY, pillW, pillH, pillH / 2);
  ctx.stroke();

  // Small accent indicator inside the pill.
  ctx.fillStyle = accent;
  const dotR = 5 * u;
  ctx.beginPath();
  ctx.arc(pillX + 20 * u, centerY, dotR, 0, Math.PI * 2);
  ctx.fill();

  ctx.font = "800 " + Math.round(fontSize) + 'px "Inter", system-ui, sans-serif';
  ctx.textAlign = "left";
  ctx.textBaseline = "middle";

  let penX = pillX + Math.max(padX, 32 * u);
  const gridLeft = penX;
  const gridWidth = totalWidth;
  penX = (w - gridWidth) / 2;

  // Keep the text centered independently of the dot.
  if (penX < gridLeft) penX = gridLeft;

  for (let i = 0; i < words.length; i += 1) {
    const word = words[i];
    const wordW = widths[i];
    const isEmphasis =
      hasEmphasis && word.toLowerCase().replace(/[^a-z0-9]/g, "") === emphasis.replace(/[^a-z0-9]/g, "");
    if (isEmphasis) {
      const highlightPad = emphasisPad / 2;
      ctx.fillStyle = accent;
      roundedRect(
        ctx,
        penX - highlightPad,
        centerY - fontSize * 0.66,
        wordW + emphasisPad,
        fontSize * 1.32,
        fontSize * 0.3
      );
      ctx.fill();
      ctx.fillStyle = "#0B0D10";
      ctx.fillText(word, penX, centerY + 1 * u);
      penX += wordW + emphasisPad + gap;
    } else {
      ctx.fillStyle = ink;
      ctx.fillText(word, penX, centerY + 1 * u);
      penX += wordW + gap;
    }
  }

  // Progress underline inside the pill.
  const barPad = 24 * u;
  const barW = Math.max(0, (pillW - barPad * 2) * easeOut(p));
  ctx.fillStyle = accent;
  ctx.globalAlpha = alpha * 0.85;
  ctx.fillRect(pillX + barPad, pillY + pillH - 8 * u, barW, 3 * u);

  ctx.restore();
}

function roundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  width: number,
  height: number,
  radius: number
): void {
  const r = Math.max(0, Math.min(radius, width / 2, height / 2));
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + width - r, y);
  ctx.quadraticCurveTo(x + width, y, x + width, y + r);
  ctx.lineTo(x + width, y + height - r);
  ctx.quadraticCurveTo(x + width, y + height, x + width - r, y + height);
  ctx.lineTo(x + r, y + height);
  ctx.quadraticCurveTo(x, y + height, x, y + height - r);
  ctx.lineTo(x, y + r);
  ctx.quadraticCurveTo(x, y, x + r, y);
  ctx.closePath();
}`;

const METRIC_COUNTER_SOURCE = `export function render(
  ctx: CanvasRenderingContext2D,
  state: {
    width: number;
    height: number;
    time: number;
    duration: number;
    progress: number;
    props: Record<string, string | number | boolean>;
  }
): void {
  const w = Number(state.width) || 1920;
  const h = Number(state.height) || 1080;
  const p = Math.max(0, Math.min(1, Number(state.progress) || 0));
  const props = state.props || {};
  const label =
    typeof props.label === "string" && props.label.trim()
      ? props.label
      : "Monthly Active Users";
  const prefix = typeof props.prefix === "string" ? props.prefix : "";
  const suffix = typeof props.suffix === "string" ? props.suffix : "+";
  const targetValue =
    typeof props.targetValue === "number" && Number.isFinite(props.targetValue)
      ? props.targetValue
      : 128400;
  const trend =
    typeof props.trend === "number" && Number.isFinite(props.trend)
      ? props.trend
      : 12.5;
  const trendLabel =
    typeof props.trendLabel === "string" && props.trendLabel.trim()
      ? props.trendLabel
      : "vs last month";
  const accent =
    typeof props.accentColor === "string" && props.accentColor.trim()
      ? props.accentColor
      : "#38BDF8";
  const decimalsRaw =
    typeof props.decimals === "number" && Number.isFinite(props.decimals)
      ? Math.round(props.decimals)
      : 0;
  const decimals = Math.max(0, Math.min(3, decimalsRaw));
  const u = Math.min(w / 1920, h / 1080);

  const easeOut = (v: number): number => {
    const t = Math.max(0, Math.min(1, v));
    return 1 - Math.pow(1 - t, 3);
  };
  const measure = (value: string, size: number): number => {
    try {
      if (typeof ctx.measureText === "function") {
        const metrics = ctx.measureText(value);
        if (
          metrics &&
          typeof metrics.width === "number" &&
          Number.isFinite(metrics.width) &&
          metrics.width > 0
        ) {
          return metrics.width;
        }
      }
    } catch {
      // fall back to estimate
    }
    return value.length * size * 0.58;
  };
  const formatNumber = (value: number, places: number): string => {
    const fixed = value.toFixed(places);
    const parts = fixed.split(".");
    let integerPart = parts[0];
    let sign = "";
    if (integerPart.charAt(0) === "-") {
      sign = "-";
      integerPart = integerPart.slice(1);
    }
    let out = "";
    for (let i = 0; i < integerPart.length; i += 1) {
      if (i > 0 && (integerPart.length - i) % 3 === 0) out += ",";
      out += integerPart.charAt(i);
    }
    return sign + out + (parts.length > 1 ? "." + parts[1] : "");
  };

  const cardW = Math.min(680 * u, w * 0.78);
  const cardH = 340 * u;
  const cardX = (w - cardW) / 2;
  const cardY = (h - cardH) / 2;
  const padX = 56 * u;
  const enter = easeOut(p / 0.3);
  const valueProgress = easeOut(p / 0.85);
  const currentValue = targetValue * valueProgress;
  const alpha = Math.max(0, Math.min(1, 0.25 + 0.75 * enter));
  const positive = trend >= 0;
  const trendColor = positive ? "#34D399" : "#EF4444";

  ctx.save();
  ctx.globalAlpha = alpha;
  const scale = 0.94 + 0.06 * enter;
  ctx.translate(w / 2, h / 2);
  ctx.scale(scale, scale);
  ctx.translate(-w / 2, -h / 2);

  ctx.shadowColor = "rgba(0, 0, 0, 0.55)";
  ctx.shadowBlur = 40 * u;
  ctx.shadowOffsetY = 14 * u;
  ctx.fillStyle = "rgba(18, 22, 28, 0.94)";
  roundedRect(ctx, cardX, cardY, cardW, cardH, 24 * u);
  ctx.fill();
  ctx.shadowColor = "transparent";
  ctx.shadowBlur = 0;
  ctx.shadowOffsetY = 0;

  ctx.strokeStyle = "rgba(255, 255, 255, 0.09)";
  ctx.lineWidth = Math.max(1, 2 * u);
  roundedRect(ctx, cardX, cardY, cardW, cardH, 24 * u);
  ctx.stroke();

  // Accent strip on the left.
  ctx.fillStyle = accent;
  roundedRect(ctx, cardX, cardY + 34 * u, 8 * u, cardH - 68 * u, 4 * u);
  ctx.fill();

  ctx.textAlign = "left";
  ctx.textBaseline = "middle";
  const labelFont = Math.max(12, Math.round(20 * u));
  ctx.font = "700 " + labelFont + 'px "Inter", system-ui, sans-serif';
  ctx.fillStyle = "rgba(148, 163, 184, 0.95)";
  ctx.fillText(label.toUpperCase(), cardX + padX, cardY + 66 * u);

  const display = prefix + formatNumber(currentValue, decimals) + suffix;
  let numberFont = Math.max(28, Math.round(96 * u));
  const maxNumberWidth = cardW - padX * 2;
  ctx.font = "800 " + numberFont + 'px "Inter", system-ui, sans-serif';
  let numberWidth = measure(display, numberFont);
  if (numberWidth > maxNumberWidth && numberWidth > 0) {
    numberFont = Math.max(24 * u, numberFont * (maxNumberWidth / numberWidth));
    ctx.font = "800 " + Math.round(numberFont) + 'px "Inter", system-ui, sans-serif';
    numberWidth = measure(display, numberFont);
  }
  ctx.fillStyle = "#F8FAFC";
  ctx.fillText(display, cardX + padX, cardY + 158 * u);

  // Trend badge.
  const trendText = Math.abs(trend).toFixed(1) + "%";
  const trendFont = Math.max(11, Math.round(18 * u));
  ctx.font = "700 " + trendFont + 'px "Inter", system-ui, sans-serif';
  const trendTextW = measure(trendText, trendFont);
  const badgeH = 44 * u;
  const badgeW = trendTextW + 58 * u;
  const badgeX = cardX + padX;
  const badgeY = cardY + 218 * u;
  const badgeAlpha = easeOut((p - 0.2) / 0.35);
  const badgeScale = 0.85 + 0.15 * badgeAlpha;

  ctx.save();
  ctx.translate(badgeX + badgeW / 2, badgeY + badgeH / 2);
  ctx.scale(badgeScale, badgeScale);
  ctx.translate(-(badgeX + badgeW / 2), -(badgeY + badgeH / 2));
  ctx.globalAlpha = alpha * Math.max(0.25, badgeAlpha);
  ctx.fillStyle = trendColor;
  roundedRect(ctx, badgeX, badgeY, badgeW, badgeH, badgeH / 2);
  ctx.fill();
  ctx.fillStyle = "#0B0D10";
  // Triangle indicator.
  const triX = badgeX + 22 * u;
  const triY = badgeY + badgeH / 2;
  const triR = 7 * u;
  ctx.beginPath();
  if (positive) {
    ctx.moveTo(triX, triY - triR);
    ctx.lineTo(triX + triR, triY + triR * 0.8);
    ctx.lineTo(triX - triR, triY + triR * 0.8);
  } else {
    ctx.moveTo(triX, triY + triR);
    ctx.lineTo(triX + triR, triY - triR * 0.8);
    ctx.lineTo(triX - triR, triY - triR * 0.8);
  }
  ctx.closePath();
  ctx.fill();
  ctx.fillStyle = "#0B0D10";
  ctx.font = "700 " + trendFont + 'px "Inter", system-ui, sans-serif';
  ctx.fillText(trendText, badgeX + 42 * u, badgeY + badgeH / 2);
  ctx.restore();

  ctx.globalAlpha = alpha * Math.max(0.3, badgeAlpha);
  ctx.fillStyle = "rgba(148, 163, 184, 0.9)";
  const trendLabelFont = Math.max(11, Math.round(17 * u));
  ctx.font = "500 " + trendLabelFont + 'px "Inter", system-ui, sans-serif';
  ctx.fillText(trendLabel, badgeX + badgeW + 16 * u, badgeY + badgeH / 2);

  // Progress bar along the card bottom.
  const barX = cardX + padX;
  const barY = cardY + cardH - 42 * u;
  const barMaxW = cardW - padX * 2;
  ctx.globalAlpha = alpha * 0.25;
  ctx.fillStyle = "#F8FAFC";
  roundedRect(ctx, barX, barY, barMaxW, 6 * u, 3 * u);
  ctx.fill();
  ctx.globalAlpha = alpha;
  ctx.fillStyle = accent;
  roundedRect(ctx, barX, barY, Math.max(0, barMaxW * easeOut(p)), 6 * u, 3 * u);
  ctx.fill();

  ctx.restore();
}

function roundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  width: number,
  height: number,
  radius: number
): void {
  const r = Math.max(0, Math.min(radius, width / 2, height / 2));
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + width - r, y);
  ctx.quadraticCurveTo(x + width, y, x + width, y + r);
  ctx.lineTo(x + width, y + height - r);
  ctx.quadraticCurveTo(x + width, y + height, x + width - r, y + height);
  ctx.lineTo(x + r, y + height);
  ctx.quadraticCurveTo(x, y + height, x, y + height - r);
  ctx.lineTo(x, y + r);
  ctx.quadraticCurveTo(x, y, x + r, y);
  ctx.closePath();
}`;

const TITLE_REVEAL_SOURCE = `export function render(
  ctx: CanvasRenderingContext2D,
  state: {
    width: number;
    height: number;
    time: number;
    duration: number;
    progress: number;
    props: Record<string, string | number | boolean>;
  }
): void {
  const w = Number(state.width) || 1920;
  const h = Number(state.height) || 1080;
  const p = Math.max(0, Math.min(1, Number(state.progress) || 0));
  const props = state.props || {};
  const title =
    typeof props.title === "string" && props.title.trim()
      ? props.title
      : "CUTCODE STUDIO";
  const subtitle =
    typeof props.subtitle === "string" && props.subtitle.trim()
      ? props.subtitle
      : "EDIT AT THE SPEED OF THOUGHT";
  const accent =
    typeof props.accentColor === "string" && props.accentColor.trim()
      ? props.accentColor
      : "#38BDF8";
  const u = Math.min(w / 1920, h / 1080);

  const easeOut = (v: number): number => {
    const t = Math.max(0, Math.min(1, v));
    return 1 - Math.pow(1 - t, 3);
  };
  const measure = (value: string, size: number): number => {
    try {
      if (typeof ctx.measureText === "function") {
        const metrics = ctx.measureText(value);
        if (
          metrics &&
          typeof metrics.width === "number" &&
          Number.isFinite(metrics.width) &&
          metrics.width > 0
        ) {
          return metrics.width;
        }
      }
    } catch {
      // fall back to estimate
    }
    return value.length * size * 0.58;
  };

  const centerX = w / 2;
  const centerY = h * 0.5;
  let titleSize = Math.max(30, Math.round(92 * u));
  const maxTitleWidth = w * 0.8;
  ctx.font = "800 " + titleSize + 'px "Inter", system-ui, sans-serif';
  const rawTitleWidth = measure(title, titleSize);
  if (rawTitleWidth > maxTitleWidth && rawTitleWidth > 0) {
    titleSize = Math.max(22, titleSize * (maxTitleWidth / rawTitleWidth));
  }

  const titleReveal = easeOut((p - 0.06) / 0.42);
  const ruleReveal = easeOut((p - 0.28) / 0.34);
  const subtitleReveal = easeOut((p - 0.5) / 0.3);
  const barH = 68 * u * easeOut(p / 0.35);
  const baselineY = centerY + titleSize * 0.74;

  ctx.save();

  // Cinematic letterbox bars.
  ctx.globalAlpha = 1;
  ctx.fillStyle = "rgba(11, 13, 16, 0.62)";
  ctx.fillRect(0, 0, w, barH);
  ctx.fillRect(0, h - barH, w, barH);

  // Masked title reveal expanding from the center.
  const maskW = w * 0.84 * titleReveal;
  ctx.save();
  ctx.beginPath();
  ctx.rect(centerX - maskW / 2, centerY - titleSize * 1.05, maskW, titleSize * 1.75);
  ctx.clip();
  ctx.font = "800 " + Math.round(titleSize) + 'px "Inter", system-ui, sans-serif';
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillStyle = "#FFFFFF";
  ctx.shadowColor = "rgba(0, 0, 0, 0.65)";
  ctx.shadowBlur = 30 * u;
  ctx.shadowOffsetY = 8 * u;
  ctx.fillText(title, centerX, centerY);
  ctx.restore();

  // Expanding hairline rule.
  const ruleW = Math.max(0, 440 * u * ruleReveal);
  ctx.globalAlpha = Math.max(0.08, ruleReveal);
  ctx.strokeStyle = accent;
  ctx.lineWidth = Math.max(1, 2 * u);
  ctx.beginPath();
  ctx.moveTo(centerX - ruleW / 2, baselineY);
  ctx.lineTo(centerX + ruleW / 2, baselineY);
  ctx.stroke();

  ctx.fillStyle = accent;
  ctx.beginPath();
  ctx.arc(centerX, baselineY, 4.5 * u, 0, Math.PI * 2);
  ctx.fill();

  // Subtitle fades in under the rule.
  const subtitleSize = Math.max(12, Math.round(24 * u));
  ctx.globalAlpha = Math.max(0, Math.min(1, subtitleReveal * 0.9));
  ctx.fillStyle = "#E2E8F0";
  ctx.font = "600 " + subtitleSize + 'px "Inter", system-ui, sans-serif';
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText(subtitle, centerX, baselineY + 46 * u);

  ctx.restore();
}`;

const CALLOUT_BADGE_SOURCE = `export function render(
  ctx: CanvasRenderingContext2D,
  state: {
    width: number;
    height: number;
    time: number;
    duration: number;
    progress: number;
    props: Record<string, string | number | boolean>;
  }
): void {
  const w = Number(state.width) || 1920;
  const h = Number(state.height) || 1080;
  const p = Math.max(0, Math.min(1, Number(state.progress) || 0));
  const time = Number(state.time) || 0;
  const props = state.props || {};
  const label =
    typeof props.label === "string" && props.label.trim()
      ? props.label
      : "FEATURED";
  const value =
    typeof props.value === "string" && props.value.trim()
      ? props.value
      : "4K HDR";
  const accent =
    typeof props.accentColor === "string" && props.accentColor.trim()
      ? props.accentColor
      : "#F59E0B";
  const corner =
    typeof props.corner === "string" && props.corner.trim()
      ? props.corner
      : "top-right";
  const u = Math.min(w / 1920, h / 1080);

  const easeOut = (v: number): number => {
    const t = Math.max(0, Math.min(1, v));
    return 1 - Math.pow(1 - t, 3);
  };
  const measure = (text: string, size: number): number => {
    try {
      if (typeof ctx.measureText === "function") {
        const metrics = ctx.measureText(text);
        if (
          metrics &&
          typeof metrics.width === "number" &&
          Number.isFinite(metrics.width) &&
          metrics.width > 0
        ) {
          return metrics.width;
        }
      }
    } catch {
      // fall back to estimate
    }
    return text.length * size * 0.58;
  };

  const isRight = corner.indexOf("right") !== -1;
  const isTop = corner.indexOf("top") !== -1;
  const cardW = 320 * u;
  const cardH = 116 * u;
  const margin = 84 * u;
  const cardX = isRight ? w - margin - cardW : margin;
  const cardY = isTop ? margin : h - margin - cardH;

  const enter = easeOut(p / 0.3);
  const alpha = Math.max(0, Math.min(1, 0.2 + 0.8 * enter));
  const cardScale = 0.9 + 0.1 * enter;

  // Arrow points from the card toward the subject.
  const startX = isRight ? cardX : cardX + cardW;
  const startY = isTop ? cardY + cardH * 0.72 : cardY + cardH * 0.28;
  const targetX = isRight ? w * 0.54 : w * 0.46;
  const targetY = isTop ? h * 0.66 : h * 0.34;
  const arrowProgress = easeOut((p - 0.12) / 0.45);
  const endX = startX + (targetX - startX) * arrowProgress;
  const endY = startY + (targetY - startY) * arrowProgress;
  const angle = Math.atan2(endY - startY, endX - startX);
  const headLen = 24 * u;

  ctx.save();
  ctx.globalAlpha = alpha;

  // Glowing target ring (pulses deterministically with clip time).
  const pulse = 0.5 + 0.5 * Math.sin(time * Math.PI * 4);
  ctx.strokeStyle = accent;
  ctx.lineWidth = Math.max(1, 3 * u);
  ctx.shadowColor = accent;
  ctx.shadowBlur = 18 * u;
  ctx.beginPath();
  ctx.arc(targetX, targetY, (16 + 6 * pulse) * u, 0, Math.PI * 2);
  ctx.stroke();
  ctx.shadowBlur = 0;
  ctx.shadowColor = "transparent";
  ctx.fillStyle = accent;
  ctx.beginPath();
  ctx.arc(targetX, targetY, 5 * u, 0, Math.PI * 2);
  ctx.fill();

  // Callout arrow line + head.
  if (arrowProgress > 0.01) {
    ctx.strokeStyle = accent;
    ctx.lineWidth = 7 * u;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    ctx.shadowColor = accent;
    ctx.shadowBlur = 20 * u;
    ctx.beginPath();
    ctx.moveTo(startX, startY);
    ctx.lineTo(endX, endY);
    ctx.stroke();

    ctx.beginPath();
    ctx.moveTo(endX, endY);
    ctx.lineTo(
      endX - Math.cos(angle - 0.55) * headLen,
      endY - Math.sin(angle - 0.55) * headLen
    );
    ctx.moveTo(endX, endY);
    ctx.lineTo(
      endX - Math.cos(angle + 0.55) * headLen,
      endY - Math.sin(angle + 0.55) * headLen
    );
    ctx.stroke();
    ctx.shadowBlur = 0;
    ctx.shadowColor = "transparent";
  }

  // Label card.
  ctx.translate(cardX + cardW / 2, cardY + cardH / 2);
  ctx.scale(cardScale, cardScale);
  ctx.translate(-(cardX + cardW / 2), -(cardY + cardH / 2));

  ctx.shadowColor = accent;
  ctx.shadowBlur = 32 * u;
  ctx.fillStyle = "rgba(18, 22, 28, 0.95)";
  roundedRect(ctx, cardX, cardY, cardW, cardH, 20 * u);
  ctx.fill();
  ctx.shadowBlur = 0;
  ctx.shadowColor = "transparent";

  ctx.strokeStyle = accent;
  ctx.lineWidth = Math.max(1, 2.5 * u);
  roundedRect(ctx, cardX, cardY, cardW, cardH, 20 * u);
  ctx.stroke();

  ctx.fillStyle = accent;
  roundedRect(ctx, cardX + 18 * u, cardY + 22 * u, 7 * u, cardH - 44 * u, 3.5 * u);
  ctx.fill();

  ctx.textAlign = "left";
  ctx.textBaseline = "middle";
  const labelFont = Math.max(10, Math.round(15 * u));
  ctx.font = "700 " + labelFont + 'px "Inter", system-ui, sans-serif';
  ctx.fillStyle = accent;
  ctx.fillText(label.toUpperCase(), cardX + 42 * u, cardY + 36 * u);

  let valueFont = Math.max(20, Math.round(40 * u));
  const maxValueW = cardW - 66 * u;
  ctx.font = "800 " + valueFont + 'px "Inter", system-ui, sans-serif';
  const valueW = measure(value, valueFont);
  if (valueW > maxValueW && valueW > 0) {
    valueFont = Math.max(16 * u, valueFont * (maxValueW / valueW));
  }
  ctx.fillStyle = "#F8FAFC";
  ctx.font = "800 " + Math.round(valueFont) + 'px "Inter", system-ui, sans-serif';
  ctx.fillText(value, cardX + 42 * u, cardY + 76 * u);

  ctx.restore();
}

function roundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  width: number,
  height: number,
  radius: number
): void {
  const r = Math.max(0, Math.min(radius, width / 2, height / 2));
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + width - r, y);
  ctx.quadraticCurveTo(x + width, y, x + width, y + r);
  ctx.lineTo(x + width, y + height - r);
  ctx.quadraticCurveTo(x + width, y + height, x + width - r, y + height);
  ctx.lineTo(x + r, y + height);
  ctx.quadraticCurveTo(x, y + height, x, y + height - r);
  ctx.lineTo(x, y + r);
  ctx.quadraticCurveTo(x, y, x + r, y);
  ctx.closePath();
}`;

const BROLL_FRAME_SOURCE = `export function render(
  ctx: CanvasRenderingContext2D,
  state: {
    width: number;
    height: number;
    time: number;
    duration: number;
    progress: number;
    props: Record<string, string | number | boolean>;
  }
): void {
  const w = Number(state.width) || 1920;
  const h = Number(state.height) || 1080;
  const p = Math.max(0, Math.min(1, Number(state.progress) || 0));
  const props = state.props || {};
  const label =
    typeof props.label === "string" && props.label.trim()
      ? props.label
      : "B-ROLL";
  const accent =
    typeof props.accentColor === "string" && props.accentColor.trim()
      ? props.accentColor
      : "#38BDF8";
  const position =
    typeof props.position === "string" && props.position.trim()
      ? props.position
      : "right";
  const u = Math.min(w / 1920, h / 1080);

  const easeOut = (v: number): number => {
    const t = Math.max(0, Math.min(1, v));
    return 1 - Math.pow(1 - t, 3);
  };
  const measure = (text: string, size: number): number => {
    try {
      if (typeof ctx.measureText === "function") {
        const metrics = ctx.measureText(text);
        if (
          metrics &&
          typeof metrics.width === "number" &&
          Number.isFinite(metrics.width) &&
          metrics.width > 0
        ) {
          return metrics.width;
        }
      }
    } catch {
      // fall back to estimate
    }
    return text.length * size * 0.58;
  };

  const frameW = Math.min(640 * u, w * 0.42);
  const frameH = frameW * 0.5625;
  const margin = 72 * u;
  let frameX = w - frameW - margin;
  if (position === "left") frameX = margin;
  else if (position === "center") frameX = (w - frameW) / 2;
  const frameY = h - frameH - margin - 12 * u;

  const enter = easeOut(p / 0.35);
  const alpha = Math.max(0, Math.min(1, 0.22 + 0.78 * enter));
  const scale = 0.94 + 0.06 * enter;
  const centerX = frameX + frameW / 2;
  const centerY = frameY + frameH / 2;
  const radius = 26 * u;

  ctx.save();
  ctx.globalAlpha = alpha;
  ctx.translate(centerX, centerY);
  ctx.scale(scale, scale);
  ctx.translate(-centerX, -centerY);

  // Subtle inner veil + glowing rounded border.
  ctx.fillStyle = "rgba(11, 13, 16, 0.06)";
  roundedRect(ctx, frameX, frameY, frameW, frameH, radius);
  ctx.fill();

  ctx.shadowColor = accent;
  ctx.shadowBlur = 28 * u;
  ctx.strokeStyle = accent;
  ctx.lineWidth = Math.max(2, 5 * u);
  roundedRect(ctx, frameX, frameY, frameW, frameH, radius);
  ctx.stroke();
  ctx.shadowBlur = 0;
  ctx.shadowColor = "transparent";

  ctx.strokeStyle = "rgba(255, 255, 255, 0.78)";
  ctx.lineWidth = Math.max(1, 1.5 * u);
  roundedRect(ctx, frameX, frameY, frameW, frameH, radius);
  ctx.stroke();

  // Corner accent brackets.
  const inset = 18 * u;
  const bracketLen = 38 * u * (0.5 + 0.5 * enter);
  const bx0 = frameX + inset;
  const by0 = frameY + inset;
  const bx1 = frameX + frameW - inset;
  const by1 = frameY + frameH - inset;
  ctx.strokeStyle = accent;
  ctx.lineWidth = Math.max(2, 6 * u);
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  ctx.beginPath();
  ctx.moveTo(bx0, by0 + bracketLen);
  ctx.lineTo(bx0, by0);
  ctx.lineTo(bx0 + bracketLen, by0);
  ctx.moveTo(bx1 - bracketLen, by0);
  ctx.lineTo(bx1, by0);
  ctx.lineTo(bx1, by0 + bracketLen);
  ctx.moveTo(bx1, by1 - bracketLen);
  ctx.lineTo(bx1, by1);
  ctx.lineTo(bx1 - bracketLen, by1);
  ctx.moveTo(bx0 + bracketLen, by1);
  ctx.lineTo(bx0, by1);
  ctx.lineTo(bx0, by1 - bracketLen);
  ctx.stroke();

  // Bottom progress bar.
  const barPad = 22 * u;
  const barMaxW = frameW - barPad * 2;
  ctx.fillStyle = "rgba(11, 13, 16, 0.45)";
  roundedRect(ctx, frameX + barPad, frameY + frameH - 20 * u, barMaxW, 5 * u, 2.5 * u);
  ctx.fill();
  ctx.fillStyle = accent;
  roundedRect(
    ctx,
    frameX + barPad,
    frameY + frameH - 20 * u,
    Math.max(0, barMaxW * easeOut(p)),
    5 * u,
    2.5 * u
  );
  ctx.fill();

  // Tag pill overlapping the top-left corner.
  const tagText = label.toUpperCase();
  const tagFont = Math.max(11, Math.round(16 * u));
  ctx.font = "700 " + tagFont + 'px "Inter", system-ui, sans-serif';
  const tagW = Math.max(104 * u, measure(tagText, tagFont) + 38 * u);
  const tagH = 36 * u;
  const tagX = frameX + 26 * u;
  const tagY = frameY - tagH / 2;
  ctx.shadowColor = accent;
  ctx.shadowBlur = 18 * u;
  ctx.fillStyle = accent;
  roundedRect(ctx, tagX, tagY, tagW, tagH, tagH / 2);
  ctx.fill();
  ctx.shadowBlur = 0;
  ctx.shadowColor = "transparent";

  ctx.fillStyle = "#0B0D10";
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.font = "700 " + tagFont + 'px "Inter", system-ui, sans-serif';
  ctx.fillText(tagText, tagX + tagW / 2, tagY + tagH / 2 + 1 * u);

  ctx.restore();
}

function roundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  width: number,
  height: number,
  radius: number
): void {
  const r = Math.max(0, Math.min(radius, width / 2, height / 2));
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.lineTo(x + width - r, y);
  ctx.quadraticCurveTo(x + width, y, x + width, y + r);
  ctx.lineTo(x + width, y + height - r);
  ctx.quadraticCurveTo(x + width, y + height, x + width - r, y + height);
  ctx.lineTo(x + r, y + height);
  ctx.quadraticCurveTo(x, y + height, x, y + height - r);
  ctx.lineTo(x, y + r);
  ctx.quadraticCurveTo(x, y, x + r, y);
  ctx.closePath();
}`;

/** The six built-in, reusable Canvas2D motion-graphics templates. */
export const BUILTIN_TEMPLATES: readonly BuiltinTemplate[] = [
  {
    id: "kinetic-lower-third",
    name: "Kinetic Lower Third",
    description:
      "Animated accent bar with a bold title, subtitle and label chip that slides in from the left.",
    category: "Lower Thirds",
    defaultDuration: 4,
    modulePath: "motion/kinetic-lower-third.ts",
    propSchema: [
      {
        key: "title",
        label: "Title",
        type: "text",
        defaultValue: "CutCode Studio",
      },
      {
        key: "subtitle",
        label: "Subtitle",
        type: "text",
        defaultValue: "AI-native motion graphics, rendered live",
      },
      {
        key: "label",
        label: "Chip Label",
        type: "text",
        defaultValue: "Motion GFX",
      },
      {
        key: "accentColor",
        label: "Accent Color",
        type: "color",
        defaultValue: "#38BDF8",
      },
    ],
    tags: ["lower-third", "title", "intro", "kinetic"],
    source: KINETIC_LOWER_THIRD_SOURCE,
  },
  {
    id: "caption-pop",
    name: "Caption Pop",
    description:
      "High-contrast social caption pill with an emphasized keyword highlight and animated progress underline.",
    category: "Captions",
    defaultDuration: 3,
    modulePath: "motion/caption-pop.ts",
    propSchema: [
      {
        key: "text",
        label: "Caption Text",
        type: "text",
        defaultValue: "This changes everything",
      },
      {
        key: "emphasis",
        label: "Emphasized Word",
        type: "text",
        defaultValue: "everything",
      },
      {
        key: "accentColor",
        label: "Accent Color",
        type: "color",
        defaultValue: "#F59E0B",
      },
      {
        key: "backgroundColor",
        label: "Background",
        type: "color",
        defaultValue: "#0B0D10",
      },
      {
        key: "textColor",
        label: "Text Color",
        type: "color",
        defaultValue: "#FFFFFF",
      },
    ],
    tags: ["caption", "subtitle", "social", "explainer"],
    source: CAPTION_POP_SOURCE,
  },
  {
    id: "metric-counter",
    name: "Metric Counter",
    description:
      "Animated KPI stat card that counts from 0 to targetValue with a trend badge and progress bar.",
    category: "Data & KPIs",
    defaultDuration: 4,
    modulePath: "motion/metric-counter.ts",
    propSchema: [
      {
        key: "label",
        label: "Metric Label",
        type: "text",
        defaultValue: "Monthly Active Users",
      },
      {
        key: "targetValue",
        label: "Target Value",
        type: "number",
        defaultValue: 128400,
        min: 0,
        step: 100,
        keyframable: true,
      },
      {
        key: "prefix",
        label: "Prefix",
        type: "text",
        defaultValue: "",
      },
      {
        key: "suffix",
        label: "Suffix",
        type: "text",
        defaultValue: "+",
      },
      {
        key: "trend",
        label: "Trend (%)",
        type: "number",
        defaultValue: 12.5,
        min: -100,
        max: 100,
        step: 0.1,
        keyframable: true,
      },
      {
        key: "trendLabel",
        label: "Trend Label",
        type: "text",
        defaultValue: "vs last month",
      },
      {
        key: "decimals",
        label: "Decimals",
        type: "number",
        defaultValue: 0,
        min: 0,
        max: 3,
        step: 1,
      },
      {
        key: "accentColor",
        label: "Accent Color",
        type: "color",
        defaultValue: "#38BDF8",
      },
    ],
    tags: ["metric", "kpi", "counter", "stats", "data"],
    source: METRIC_COUNTER_SOURCE,
  },
  {
    id: "title-reveal",
    name: "Title Reveal",
    description:
      "Masked cinematic center title with expanding hairline rule, subtitle and letterbox bars.",
    category: "Titles",
    defaultDuration: 5,
    modulePath: "motion/title-reveal.ts",
    propSchema: [
      {
        key: "title",
        label: "Title",
        type: "text",
        defaultValue: "CUTCODE STUDIO",
      },
      {
        key: "subtitle",
        label: "Subtitle",
        type: "text",
        defaultValue: "EDIT AT THE SPEED OF THOUGHT",
      },
      {
        key: "accentColor",
        label: "Accent Color",
        type: "color",
        defaultValue: "#38BDF8",
      },
    ],
    tags: ["title", "cinematic", "reveal", "intro"],
    source: TITLE_REVEAL_SOURCE,
  },
  {
    id: "callout-badge",
    name: "Callout Badge",
    description:
      "Animated corner callout with a glowing label card, extending arrow and pulsing target ring.",
    category: "Callouts",
    defaultDuration: 3.5,
    modulePath: "motion/callout-badge.ts",
    propSchema: [
      {
        key: "label",
        label: "Label",
        type: "text",
        defaultValue: "FEATURED",
      },
      {
        key: "value",
        label: "Value",
        type: "text",
        defaultValue: "4K HDR",
      },
      {
        key: "accentColor",
        label: "Accent Color",
        type: "color",
        defaultValue: "#F59E0B",
      },
      {
        key: "corner",
        label: "Corner",
        type: "select",
        defaultValue: "top-right",
        options: ["top-right", "top-left", "bottom-right", "bottom-left"],
      },
    ],
    tags: ["callout", "badge", "annotation", "glow"],
    source: CALLOUT_BADGE_SOURCE,
  },
  {
    id: "broll-frame",
    name: "B-Roll Frame",
    description:
      "Rounded picture-in-picture frame border with corner brackets, glowing tag pill and progress bar.",
    category: "Frames",
    defaultDuration: 5,
    modulePath: "motion/broll-frame.ts",
    propSchema: [
      {
        key: "label",
        label: "Tag",
        type: "text",
        defaultValue: "B-ROLL",
      },
      {
        key: "accentColor",
        label: "Accent Color",
        type: "color",
        defaultValue: "#38BDF8",
      },
      {
        key: "position",
        label: "Position",
        type: "select",
        defaultValue: "right",
        options: ["right", "left", "center"],
      },
    ],
    tags: ["b-roll", "pip", "frame", "split-screen", "border"],
    source: BROLL_FRAME_SOURCE,
  },
] as const;

const templatesById = new Map<string, BuiltinTemplate>(
  BUILTIN_TEMPLATES.map((template) => [template.id, template]),
);

/** Look up one of the built-in templates by id (e.g. `"metric-counter"`). */
export function getBuiltinTemplate(id: string): BuiltinTemplate | undefined {
  return templatesById.get(id);
}

export const findBuiltinTemplate = getBuiltinTemplate;

/** Resolve default prop values from a template's `propSchema`. */
export function getTemplateDefaultProps(
  templateOrId: string | TemplateMeta,
): Record<string, PropValue> {
  const template =
    typeof templateOrId === "string"
      ? getBuiltinTemplate(templateOrId)
      : templateOrId;
  if (!template) return {};
  const props: Record<string, PropValue> = {};
  for (const field of template.propSchema) {
    props[field.key] = field.defaultValue;
  }
  return props;
}
