import "@testing-library/jest-dom/vitest";
import { useState } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen } from "@testing-library/react";
import type {
  Keyframe,
  ProjectManifest,
  TemplateMeta,
} from "../../../types/project";

// jsdom does not ship PointerEvent; provide a MouseEvent-backed polyfill so
// pointer events carry clientX/clientY (matching real browsers).
if (typeof window !== "undefined" && typeof window.PointerEvent === "undefined") {
  class PointerEventPolyfill extends MouseEvent {}
  Object.defineProperty(window, "PointerEvent", {
    value: PointerEventPolyfill,
    configurable: true,
    writable: true,
  });
}
import { useEditorStore } from "../../../store/useEditorStore";
import { ScrubNumberInput } from "../ScrubNumberInput";
import { PropertiesInspector } from "../PropertiesInspector";

const NOW = "2026-01-01T00:00:00.000Z";

const TEMPLATE_META: TemplateMeta = {
  id: "metric-counter",
  name: "Metric Counter",
  description: "Animated KPI counter",
  defaultDuration: 4,
  modulePath: "motion/metric-counter.ts",
  propSchema: [
    {
      key: "title",
      label: "Title",
      type: "text",
      defaultValue: "CutCode Studio",
    },
    {
      key: "targetValue",
      label: "Target Value",
      type: "number",
      defaultValue: 1000,
      min: 0,
      max: 100000,
      step: 100,
      keyframable: true,
    },
    {
      key: "accentColor",
      label: "Accent Color",
      type: "color",
      defaultValue: "#38BDF8",
    },
    {
      key: "corner",
      label: "Corner",
      type: "select",
      defaultValue: "top-right",
      options: ["top-right", "top-left", "bottom-right", "bottom-left"],
    },
    {
      key: "bold",
      label: "Bold",
      type: "boolean",
      defaultValue: false,
    },
  ],
};

function createManifest(): ProjectManifest {
  return {
    version: "1.0.0",
    id: "proj-test",
    name: "Test Project",
    rootDir: "/tmp/cutcode-test",
    width: 1920,
    height: 1080,
    fps: 30,
    tracks: [
      {
        id: "track-motion",
        kind: "motion_gfx",
        name: "Motion GFX",
        muted: false,
        hidden: false,
        locked: false,
        order: 0,
      },
      {
        id: "track-voice",
        kind: "voice",
        name: "Voice",
        muted: false,
        hidden: false,
        locked: false,
        order: 1,
      },
    ],
    clips: [
      {
        id: "clip-motion",
        trackId: "track-motion",
        kind: "motion_gfx",
        name: "Metric Counter",
        timelineStart: 2,
        duration: 4,
        sourceIn: 0,
        motionModule: "motion/metric-counter.ts",
        props: { title: "Launch Metrics" },
        transform: { x: 10, y: 20, scale: 1, rotation: 0, opacity: 1 },
        volume: 1,
      },
      {
        id: "clip-voice",
        trackId: "track-voice",
        kind: "voice",
        name: "Narration",
        timelineStart: 0,
        duration: 3,
        sourceIn: 0,
        sourcePath: "/tmp/voice.wav",
        transform: { x: 0, y: 0, scale: 1, rotation: 0, opacity: 1 },
        volume: 1,
      },
    ],
    templates: [TEMPLATE_META],
    createdAt: NOW,
    updatedAt: NOW,
  };
}

function storeClip(id = "clip-motion") {
  const clip = useEditorStore
    .getState()
    .manifest?.clips.find((candidate) => candidate.id === id);
  if (!clip) throw new Error(`Clip ${id} not found in store`);
  return clip;
}

function loadManifest(configure?: (manifest: ProjectManifest) => void) {
  const manifest = createManifest();
  configure?.(manifest);
  useEditorStore.getState().loadProject(manifest);
}

beforeEach(() => {
  useEditorStore.getState().reset();
});

describe("PropertiesInspector empty states", () => {
  it("shows an empty message when no clip is selected", () => {
    render(<PropertiesInspector />);
    expect(screen.getByText(/no clip selected/i)).toBeInTheDocument();
  });

  it("shows an empty message for multi-select", () => {
    loadManifest();
    useEditorStore.getState().selectClip(["clip-motion", "clip-voice"]);
    render(<PropertiesInspector />);
    expect(screen.getByText(/multiple clips selected/i)).toBeInTheDocument();
  });

  it("accepts a clipId override without a store selection", () => {
    loadManifest();
    render(<PropertiesInspector clipId="clip-motion" />);
    expect(screen.getByDisplayValue("Launch Metrics")).toBeInTheDocument();
    expect(screen.getByLabelText("X")).toBeInTheDocument();
  });
});

describe("PropertiesInspector Blender sub-panels and single-diamond keyframing", () => {
  it("collapses and expands sections from the header", () => {
    loadManifest();
    useEditorStore.getState().selectClip("clip-motion");
    render(<PropertiesInspector />);

    const header = screen.getByRole("button", { name: "Transform" });
    expect(header).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByLabelText("X")).toBeInTheDocument();

    fireEvent.click(header);
    expect(header).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByLabelText("X")).not.toBeInTheDocument();

    fireEvent.click(header);
    expect(header).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByLabelText("X")).toBeInTheDocument();
  });

  it("shows a single diamond for unkeyed properties and reveals the detail strip after adding a keyframe", () => {
    loadManifest();
    useEditorStore.getState().selectClip("clip-motion");
    useEditorStore.getState().setCurrentTime(3); // local time = 1s
    render(<PropertiesInspector />);

    const toggle = screen.getByTestId("keyframe-toggle-x");
    expect(toggle).toHaveTextContent("◇");
    expect(toggle).toHaveAttribute("aria-pressed", "false");
    expect(screen.queryByLabelText("X easing")).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Previous X keyframe" })
    ).not.toBeInTheDocument();

    fireEvent.click(toggle);

    expect(toggle).toHaveTextContent("◆");
    expect(toggle).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByTestId("keyframe-count-x")).toHaveTextContent("1");
    expect(screen.getByLabelText("X easing")).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Previous X keyframe" })
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: "Next X keyframe" })
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", { name: /X keyframe at 1\.00s/ })
    ).toBeInTheDocument();
  });
});

describe("PropertiesInspector transform, timing, and audio", () => {
  it("updates transform values and clamps opacity", () => {
    loadManifest();
    useEditorStore.getState().selectClip("clip-motion");
    render(<PropertiesInspector />);

    fireEvent.change(screen.getByLabelText("X"), {
      target: { value: "42" },
    });
    expect(storeClip().transform.x).toBe(42);

    const opacity = screen.getByLabelText("Opacity");
    fireEvent.change(opacity, { target: { value: "5" } });
    expect(storeClip().transform.opacity).toBe(1);
    fireEvent.blur(opacity);
    expect(opacity).toHaveValue("1.00");
  });

  it("scrubs numeric values by dragging the label", () => {
    loadManifest();
    useEditorStore.getState().selectClip("clip-motion");
    render(<PropertiesInspector />);

    const label = screen.getByText("X");
    fireEvent.pointerDown(label, { clientX: 100, button: 0 });
    fireEvent.pointerMove(window, { clientX: 105 });
    fireEvent.pointerUp(window);

    expect(storeClip().transform.x).toBe(15);
  });

  it("updates timing through moveClip and updateClip", () => {
    loadManifest();
    useEditorStore.getState().selectClip("clip-motion");
    render(<PropertiesInspector />);

    fireEvent.change(screen.getByLabelText("Start"), {
      target: { value: "3.5" },
    });
    expect(storeClip().timelineStart).toBe(3.5);

    fireEvent.change(screen.getByLabelText("Duration"), {
      target: { value: "5.25" },
    });
    expect(storeClip().duration).toBe(5.25);

    fireEvent.change(screen.getByLabelText("Source In"), {
      target: { value: "1.5" },
    });
    expect(storeClip().sourceIn).toBe(1.5);
  });

  it("shows audio controls for voice clips and updates volume/mute", () => {
    loadManifest();
    useEditorStore.getState().selectClip("clip-voice");
    render(<PropertiesInspector />);

    fireEvent.change(screen.getByLabelText("Volume"), {
      target: { value: "0.4" },
    });
    expect(storeClip("clip-voice").volume).toBe(0.4);

    fireEvent.change(screen.getByLabelText("Fade In"), {
      target: { value: "0.5" },
    });
    expect(storeClip("clip-voice").fadeIn).toBe(0.5);

    fireEvent.click(screen.getByLabelText("Mute"));
    expect(storeClip("clip-voice").muted).toBe(true);
  });
});

describe("PropertiesInspector keyframes", () => {
  it("toggles a keyframe at the current clip-local time", () => {
    loadManifest();
    useEditorStore.getState().selectClip("clip-motion");
    useEditorStore.getState().setCurrentTime(3); // local time = 1s
    render(<PropertiesInspector />);

    const toggle = screen.getByRole("button", { name: "X keyframe" });
    expect(toggle).toHaveAttribute("aria-pressed", "false");

    fireEvent.click(toggle);

    let frames = storeClip().keyframes?.x ?? [];
    expect(frames).toHaveLength(1);
    expect(frames[0].time).toBeCloseTo(1);
    expect(frames[0].value).toBe(10);
    expect(toggle).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByTestId("keyframe-count-x")).toHaveTextContent("1");

    fireEvent.click(toggle);

    frames = storeClip().keyframes?.x ?? [];
    expect(frames).toHaveLength(0);
    expect(toggle).toHaveAttribute("aria-pressed", "false");
  });

  it("updates dynamic template props and keyframes prop.<key>", () => {
    loadManifest();
    useEditorStore.getState().selectClip("clip-motion");
    useEditorStore.getState().setCurrentTime(3);
    render(<PropertiesInspector />);

    const titleInput = screen.getByLabelText("Title");
    expect(titleInput).toHaveValue("Launch Metrics");
    fireEvent.change(titleInput, { target: { value: "Updated Title" } });
    expect(storeClip().props?.title).toBe("Updated Title");

    fireEvent.change(screen.getByLabelText("Target Value"), {
      target: { value: "2500" },
    });
    expect(storeClip().props?.targetValue).toBe(2500);

    fireEvent.change(screen.getByLabelText("Accent Color"), {
      target: { value: "#ff0000" },
    });
    expect(storeClip().props?.accentColor).toBe("#ff0000");

    fireEvent.change(screen.getByLabelText("Corner"), {
      target: { value: "bottom-left" },
    });
    expect(storeClip().props?.corner).toBe("bottom-left");

    fireEvent.click(screen.getByLabelText("Bold"));
    expect(storeClip().props?.bold).toBe(true);

    const propToggle = screen.getByRole("button", {
      name: "Target Value keyframe",
    });
    fireEvent.click(propToggle);
    const frames = storeClip().keyframes?.["prop.targetValue"] ?? [];
    expect(frames).toHaveLength(1);
    expect(frames[0].time).toBeCloseTo(1);
    expect(frames[0].value).toBe(2500);
  });

  it("changes easing, navigates prev/next, and selects keyframe chips", () => {
    loadManifest((manifest) => {
      manifest.clips[0].keyframes = {
        x: [
          { id: "kf-1", time: 0.5, value: 10, easing: "linear" },
          { id: "kf-2", time: 2, value: 20, easing: "linear" },
        ],
      };
    });
    useEditorStore.getState().selectClip("clip-motion");
    useEditorStore.getState().setCurrentTime(2.5); // local 0.5s
    render(<PropertiesInspector />);

    const easingSelect = screen.getByLabelText("X easing");
    expect(easingSelect).toBeEnabled();
    expect(easingSelect).toHaveValue("linear");

    fireEvent.change(easingSelect, { target: { value: "easeOut" } });
    const updatedFrames: Keyframe[] = storeClip().keyframes?.x ?? [];
    const first = updatedFrames.find((kf) => kf.id === "kf-1");
    expect(first?.easing).toBe("easeOut");
    expect(first?.value).toBe(10);
    expect(first?.time).toBe(0.5);
    expect(updatedFrames).toHaveLength(2);
    expect(useEditorStore.getState().selectedKeyframe).toMatchObject({
      clipId: "clip-motion",
      property: "x",
      keyframeId: "kf-1",
    });

    expect(
      screen.getByRole("button", { name: "Previous X keyframe" })
    ).toBeDisabled();

    fireEvent.click(screen.getByRole("button", { name: "Next X keyframe" }));
    expect(useEditorStore.getState().currentTime).toBeCloseTo(4);
    expect(useEditorStore.getState().selectedKeyframe?.keyframeId).toBe(
      "kf-2"
    );

    fireEvent.click(
      screen.getByRole("button", { name: "Previous X keyframe" })
    );
    expect(useEditorStore.getState().currentTime).toBeCloseTo(2.5);
    expect(useEditorStore.getState().selectedKeyframe?.keyframeId).toBe(
      "kf-1"
    );

    fireEvent.click(
      screen.getByRole("button", { name: "X keyframe at 2.00s" })
    );
    expect(useEditorStore.getState().selectedKeyframe?.keyframeId).toBe(
      "kf-2"
    );
  });

  it("responds when the selected clip changes", () => {
    loadManifest();
    useEditorStore.getState().selectClip("clip-motion");
    useEditorStore.getState().setCurrentTime(3);
    const { rerender } = render(<PropertiesInspector />);

    fireEvent.click(screen.getByRole("button", { name: "X keyframe" }));
    expect(useEditorStore.getState().selectedKeyframe?.clipId).toBe(
      "clip-motion"
    );

    act(() => {
      useEditorStore.getState().selectClip("clip-voice");
    });
    rerender(<PropertiesInspector />);
    expect(screen.getByText("Narration")).toBeInTheDocument();
    expect(screen.getByLabelText("X")).toHaveValue("0");
    expect(screen.getByLabelText("Mute")).not.toBeChecked();
    expect(useEditorStore.getState().selectedKeyframe).toBeNull();
  });
});

describe("ScrubNumberInput", () => {
  function Harness({
    onChange,
    disabled = false,
  }: {
    onChange: (value: number) => void;
    disabled?: boolean;
  }) {
    const [value, setValue] = useState(10);
    return (
      <div>
        <ScrubNumberInput
          label="Amount"
          value={value}
          onChange={(next) => {
            setValue(next);
            onChange(next);
          }}
          min={0}
          max={100}
          step={2}
          precision={1}
          suffix="px"
          disabled={disabled}
        />
        <output data-testid="amount-value">{value}</output>
      </div>
    );
  }

  it("drags by step * pixel delta, clamps typing, and formats fixed precision", () => {
    const onChange = vi.fn();
    render(<Harness onChange={onChange} />);

    const input = screen.getByLabelText("Amount");
    expect(input).toHaveValue("10.0");

    fireEvent.pointerDown(screen.getByText("Amount"), {
      clientX: 100,
      button: 0,
    });
    fireEvent.pointerMove(window, { clientX: 105 });
    fireEvent.pointerUp(window);
    expect(onChange).toHaveBeenLastCalledWith(20);
    expect(input).toHaveValue("20.0");

    fireEvent.change(input, { target: { value: "999" } });
    expect(onChange).toHaveBeenLastCalledWith(100);
    fireEvent.blur(input);
    expect(input).toHaveValue("100.0");

    fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(onChange).toHaveBeenLastCalledWith(98);
  });

  it("ignores scrubbing and typing when disabled", () => {
    const onChange = vi.fn();
    render(<Harness onChange={onChange} disabled />);

    const input = screen.getByLabelText("Amount");
    expect(input).toBeDisabled();
    fireEvent.pointerDown(screen.getByText("Amount"), {
      clientX: 100,
      button: 0,
    });
    fireEvent.pointerMove(window, { clientX: 120 });
    fireEvent.pointerUp(window);
    expect(onChange).not.toHaveBeenCalled();
  });
});
