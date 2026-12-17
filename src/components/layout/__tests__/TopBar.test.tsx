import "@testing-library/jest-dom/vitest";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { TopBar } from "../TopBar";

describe("TopBar (Blender-style)", () => {
  afterEach(() => cleanup());

  it("renders File/Edit/Render/Window/Help menus and right-aligned Export CTA", () => {
    const onOpenExport = vi.fn();
    const onNewProject = vi.fn();
    const onOpenTemplates = vi.fn();
    render(
      <TopBar
        onOpenTemplates={onOpenTemplates}
        onNewProject={onNewProject}
        onOpenExport={onOpenExport}
      />
    );

    expect(screen.getByRole("button", { name: "File" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Edit" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Render" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Window" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Help" })).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /Export/i }));
    expect(onOpenExport).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("button", { name: "File" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /New project/i }));
    expect(onNewProject).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
  });

  it("closes an open menu on Escape and outside click", () => {
    render(<TopBar onOpenTemplates={vi.fn()} />);
    fireEvent.click(screen.getByRole("button", { name: "Window" }));
    expect(screen.getByRole("menu")).toBeInTheDocument();

    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Window" }));
    expect(screen.getByRole("menu")).toBeInTheDocument();
    fireEvent.mouseDown(document.body);
    expect(screen.queryByRole("menu")).not.toBeInTheDocument();
  });
});
