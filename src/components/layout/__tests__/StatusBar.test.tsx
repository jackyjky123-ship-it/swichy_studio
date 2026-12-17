import "@testing-library/jest-dom/vitest";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { useEditorStore } from "../../../store/useEditorStore";
import { createDemoManifest } from "../../../templates/demoProject";
import { StatusBar } from "../StatusBar";

describe("StatusBar", () => {
  afterEach(() => {
    cleanup();
    useEditorStore.getState().reset();
  });

  it("renders keyboard shortcut hints and project resolution/fps", () => {
    useEditorStore.getState().loadProject(createDemoManifest());
    render(<StatusBar />);
    const bar = screen.getByTestId("status-bar");
    expect(bar).toHaveTextContent("Select");
    expect(bar).toHaveTextContent("Play");
    expect(bar).toHaveTextContent("1920×1080");
    expect(bar).toHaveTextContent("30 fps");
  });
});
