import "@testing-library/jest-dom/vitest";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { MotionFileEntry } from "../../../types/project";
import { useEditorStore } from "../../../store/useEditorStore";
import {
  onMotionFileChanged,
  onPtyExit,
  onPtyOutput,
  ptyKill,
  ptyResize,
  ptySpawn,
  ptyWrite,
  readMotionFiles,
  writeMotionFile,
} from "../../../lib/tauriBridge";
import { LeftWorkbenchPanel } from "../LeftWorkbenchPanel";

const xtermMock = vi.hoisted(() => {
  type DataListener = (data: string) => void;
  const terminals: MockTerminal[] = [];

  class MockTerminal {
    cols = 80;
    rows = 24;
    dataListeners: DataListener[] = [];
    open = vi.fn();
    write = vi.fn();
    writeln = vi.fn();
    clear = vi.fn();
    focus = vi.fn();
    dispose = vi.fn();
    loadAddon = vi.fn();
    onData = vi.fn((listener: DataListener) => {
      this.dataListeners.push(listener);
      return { dispose: vi.fn() };
    });
    constructor() {
      terminals.push(this);
    }
    emitData(data: string) {
      for (const listener of this.dataListeners) listener(data);
    }
  }

  class MockFitAddon {
    fit = vi.fn(() => {
      const term = terminals[terminals.length - 1];
      if (term) {
        term.cols = 100;
        term.rows = 30;
      }
    });
    constructor() {
      // Track fit instances for potential assertions.
    }
  }

  return {
    MockTerminal,
    MockFitAddon,
    terminals,
    reset() {
      terminals.length = 0;
    },
  };
});

vi.mock("@xterm/xterm", () => ({
  Terminal: xtermMock.MockTerminal,
}));

vi.mock("@xterm/addon-fit", () => ({
  FitAddon: xtermMock.MockFitAddon,
}));

vi.mock("../../../lib/tauriBridge", () => ({
  readMotionFiles: vi.fn(),
  writeMotionFile: vi.fn(),
  onMotionFileChanged: vi.fn(),
  onPtyOutput: vi.fn(),
  onPtyExit: vi.fn(),
  ptySpawn: vi.fn(),
  ptyWrite: vi.fn(),
  ptyResize: vi.fn(),
  ptyKill: vi.fn(),
}));

class MockResizeObserver {
  static instances: MockResizeObserver[] = [];
  observe = vi.fn();
  unobserve = vi.fn();
  disconnect = vi.fn();
  private callback: ResizeObserverCallback;
  constructor(callback: ResizeObserverCallback) {
    this.callback = callback;
    MockResizeObserver.instances.push(this);
  }
  trigger() {
    this.callback([], this as unknown as ResizeObserver);
  }
}

const VALID_SOURCE = `export function render(
  ctx: CanvasRenderingContext2D,
  state: { progress: number }
): void {
  ctx.fillRect(0, 0, Math.max(1, state.progress * 100), 10);
}`;

const EDITED_SOURCE = `${VALID_SOURCE}\n// edited in Motion Code viewer`;

const INVALID_SOURCE = `export function render(ctx: CanvasRenderingContext2D {`;

beforeEach(() => {
  vi.clearAllMocks();
  xtermMock.reset();
  MockResizeObserver.instances = [];
  vi.stubGlobal("ResizeObserver", MockResizeObserver);
  useEditorStore.getState().reset();
  vi.mocked(readMotionFiles).mockResolvedValue([]);
  vi.mocked(writeMotionFile).mockResolvedValue(undefined);
  vi.mocked(ptySpawn).mockResolvedValue(undefined);
  vi.mocked(ptyWrite).mockResolvedValue(undefined);
  vi.mocked(ptyResize).mockResolvedValue(undefined);
  vi.mocked(ptyKill).mockResolvedValue(undefined);
  vi.mocked(onPtyOutput).mockResolvedValue(() => {});
  vi.mocked(onPtyExit).mockResolvedValue(() => {});
  vi.mocked(onMotionFileChanged).mockResolvedValue(() => {});
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("LeftWorkbenchPanel", () => {
  it("switches between Live Terminal and Motion Code tabs", async () => {
    const user = userEvent.setup();
    const files: MotionFileEntry[] = [
      { relativePath: "motion/one.ts", content: VALID_SOURCE },
    ];
    render(
      <LeftWorkbenchPanel projectRoot="/projects/demo" motionFiles={files} />,
    );

    const terminalTab = screen.getByRole("tab", { name: /Live Terminal/i });
    const motionTab = screen.getByRole("tab", { name: /Motion Code/i });
    expect(terminalTab).toHaveAttribute("aria-selected", "true");
    expect(motionTab).toHaveAttribute("aria-selected", "false");
    expect(screen.getByTestId("terminal-tabpanel")).not.toHaveAttribute("hidden");
    expect(screen.getByTestId("motion-tabpanel")).toHaveAttribute("hidden");
    expect(screen.getByRole("button", { name: /Launch CLI/i })).toBeVisible();

    await user.click(motionTab);

    expect(motionTab).toHaveAttribute("aria-selected", "true");
    expect(terminalTab).toHaveAttribute("aria-selected", "false");
    expect(screen.getByTestId("motion-tabpanel")).not.toHaveAttribute("hidden");
    expect(screen.getByTestId("terminal-tabpanel")).toHaveAttribute("hidden");
    expect(screen.getByLabelText("Motion code editor")).toBeVisible();

    await user.click(terminalTab);

    expect(terminalTab).toHaveAttribute("aria-selected", "true");
    expect(screen.getByTestId("terminal-tabpanel")).not.toHaveAttribute("hidden");
    expect(screen.getByTestId("motion-tabpanel")).toHaveAttribute("hidden");
  });

  it("keeps Assistant, Terminal, and Code tabs keyboard-selectable", async () => {
    vi.mocked(readMotionFiles).mockResolvedValue([
      { relativePath: "motion/one.ts", content: VALID_SOURCE },
    ]);
    render(
      <LeftWorkbenchPanel
        projectRoot="/projects/demo"
        defaultTab="assistant"
        assistant={<div>Assistant body</div>}
      />,
    );
    await waitFor(() =>
      expect(screen.getByTestId("motion-file-count")).toHaveTextContent("1"),
    );

    const assistantTab = screen.getByRole("tab", { name: "Assistant" });
    const terminalTab = screen.getByRole("tab", { name: "Live Terminal" });
    const motionTab = screen.getByRole("tab", { name: "Motion Code" });

    assistantTab.focus();
    fireEvent.keyDown(assistantTab, { key: "ArrowRight" });
    expect(terminalTab).toHaveAttribute("aria-selected", "true");
    expect(screen.getByTestId("terminal-tabpanel")).not.toHaveAttribute("hidden");

    fireEvent.keyDown(terminalTab, { key: "ArrowRight" });
    expect(motionTab).toHaveAttribute("aria-selected", "true");
    expect(screen.getByTestId("motion-tabpanel")).not.toHaveAttribute("hidden");

    fireEvent.keyDown(motionTab, { key: "ArrowLeft" });
    expect(terminalTab).toHaveAttribute("aria-selected", "true");
  });

  it("launches, forwards input, resizes, clears and stops the PTY terminal", async () => {
    const user = userEvent.setup();
    render(<LeftWorkbenchPanel projectRoot="/projects/demo" providerId="claude" />);

    const term = xtermMock.terminals[0];
    expect(term).toBeDefined();
    expect(screen.getByTestId("terminal-status")).toHaveTextContent("Idle");

    await user.click(screen.getByRole("button", { name: /Launch CLI/i }));
    await waitFor(() => expect(ptySpawn).toHaveBeenCalledTimes(1));

    const [sessionId, cwd, providerId, cols, rows] = vi.mocked(ptySpawn).mock
      .calls[0];
    expect(typeof sessionId).toBe("string");
    expect(sessionId.length).toBeGreaterThan(0);
    expect(cwd).toBe("/projects/demo");
    expect(providerId).toBe("claude");
    expect(cols).toBeGreaterThan(0);
    expect(rows).toBeGreaterThan(0);
    expect(screen.getByTestId("terminal-status")).toHaveTextContent("Running");
    expect(screen.getByTestId("terminal-live-indicator")).toHaveClass(
      "animate-pulse",
    );

    act(() => {
      term.emitData("ls -la\n");
    });
    await waitFor(() =>
      expect(ptyWrite).toHaveBeenCalledWith(sessionId, "ls -la\n"),
    );

    const observer = MockResizeObserver.instances[0];
    expect(observer).toBeDefined();
    act(() => {
      observer.trigger();
    });
    await waitFor(() =>
      expect(ptyResize).toHaveBeenCalledWith(sessionId, 100, 30),
    );

    await user.click(screen.getByRole("button", { name: /^Clear$/i }));
    expect(term.clear).toHaveBeenCalled();

    await user.click(screen.getByRole("button", { name: /^Stop$/i }));
    await waitFor(() => expect(ptyKill).toHaveBeenCalledWith(sessionId));
    expect(screen.getByTestId("terminal-status")).toHaveTextContent("Exited");
    expect(screen.getByTestId("terminal-live-indicator")).not.toHaveClass(
      "animate-pulse",
    );
  });

  it("routes PTY output and exit events only for the active session", async () => {
    const user = userEvent.setup();
    render(<LeftWorkbenchPanel projectRoot="/projects/demo" />);
    const term = xtermMock.terminals[0];
    const outputHandler = vi.mocked(onPtyOutput).mock.calls[0]?.[0];
    const exitHandler = vi.mocked(onPtyExit).mock.calls[0]?.[0];
    expect(typeof outputHandler).toBe("function");
    expect(typeof exitHandler).toBe("function");

    await user.click(screen.getByRole("button", { name: /Launch CLI/i }));
    await waitFor(() => expect(ptySpawn).toHaveBeenCalledTimes(1));
    const sessionId = vi.mocked(ptySpawn).mock.calls[0][0];

    act(() => {
      outputHandler?.({ sessionId: "other-session", data: "ignore me" });
    });
    expect(term.write).not.toHaveBeenCalledWith("ignore me");

    act(() => {
      outputHandler?.({ sessionId, data: "hello from pty" });
    });
    expect(term.write).toHaveBeenCalledWith("hello from pty");

    act(() => {
      exitHandler?.({ sessionId: "other-session", exitCode: 1 });
    });
    expect(screen.getByTestId("terminal-status")).toHaveTextContent("Running");

    act(() => {
      exitHandler?.({ sessionId, exitCode: 0 });
    });
    expect(screen.getByTestId("terminal-status")).toHaveTextContent("Exited");
  });

  it("shows live compile status and saves edited motion code", async () => {
    const user = userEvent.setup();
    const files: MotionFileEntry[] = [
      { relativePath: "motion/one.ts", content: VALID_SOURCE },
    ];
    const onSaveMotionFile = vi.fn();
    const onMotionFilesChange = vi.fn();
    render(
      <LeftWorkbenchPanel
        projectRoot="/projects/demo"
        motionFiles={files}
        onSaveMotionFile={onSaveMotionFile}
        onMotionFilesChange={onMotionFilesChange}
      />,
    );

    await user.click(screen.getByRole("tab", { name: /Motion Code/i }));
    expect(screen.getByTestId("motion-compile-status")).toHaveTextContent("OK");
    expect(screen.getByTestId("motion-tab-compile-badge")).toHaveTextContent(
      "OK",
    );

    const editor = screen.getByLabelText("Motion code editor");
    expect(editor).toHaveValue(VALID_SOURCE);
    const saveButton = screen.getByRole("button", {
      name: /Save & Hot-Reload/i,
    });
    expect(saveButton).toBeDisabled();

    fireEvent.change(editor, { target: { value: INVALID_SOURCE } });
    expect(screen.getByTestId("motion-compile-status")).toHaveTextContent(
      "Error",
    );
    expect(screen.getByTestId("motion-tab-compile-badge")).toHaveTextContent(
      "Error",
    );
    const errorBox = screen.getByTestId("motion-compile-error");
    expect(errorBox.textContent?.trim().length).toBeGreaterThan(0);

    fireEvent.change(editor, { target: { value: EDITED_SOURCE } });
    expect(screen.getByTestId("motion-compile-status")).toHaveTextContent("OK");
    expect(saveButton).toBeEnabled();

    await user.click(saveButton);
    await waitFor(() =>
      expect(writeMotionFile).toHaveBeenCalledWith(
        "/projects/demo",
        "motion/one.ts",
        EDITED_SOURCE,
      ),
    );
    await waitFor(() =>
      expect(screen.getByTestId("motion-save-status")).toHaveTextContent(
        /Saved/i,
      ),
    );
    expect(onSaveMotionFile).toHaveBeenCalledWith(
      expect.objectContaining({
        relativePath: "motion/one.ts",
        content: EDITED_SOURCE,
      }),
    );
    expect(onMotionFilesChange).toHaveBeenCalledWith([
      expect.objectContaining({
        relativePath: "motion/one.ts",
        content: EDITED_SOURCE,
      }),
    ]);
    expect(saveButton).toBeDisabled();
    expect(editor).toHaveValue(EDITED_SOURCE);
  });

  it("loads motion files from the project, updates the count badge and switches files", async () => {
    const user = userEvent.setup();
    vi.mocked(readMotionFiles).mockResolvedValue([
      { relativePath: "motion/a.ts", content: VALID_SOURCE },
      { relativePath: "motion/b.ts", content: INVALID_SOURCE },
    ]);

    const { rerender } = render(
      <LeftWorkbenchPanel projectRoot="/projects/demo" />,
    );

    await waitFor(() =>
      expect(screen.getByTestId("motion-file-count")).toHaveTextContent("2"),
    );
    expect(readMotionFiles).toHaveBeenCalledWith("/projects/demo");

    await user.click(screen.getByRole("tab", { name: /Motion Code/i }));
    const fileSelect = screen.getByLabelText("Motion file");
    expect(fileSelect).toHaveValue("motion/a.ts");
    expect(screen.getByTestId("motion-compile-status")).toHaveTextContent("OK");

    await user.selectOptions(fileSelect, "motion/b.ts");
    expect(fileSelect).toHaveValue("motion/b.ts");
    expect(screen.getByTestId("motion-compile-status")).toHaveTextContent(
      "Error",
    );

    rerender(
      <LeftWorkbenchPanel
        projectRoot="/projects/demo"
        motionFiles={[
          { relativePath: "motion/a.ts", content: VALID_SOURCE },
          { relativePath: "motion/b.ts", content: INVALID_SOURCE },
          { relativePath: "motion/c.ts", content: VALID_SOURCE },
        ]}
      />,
    );
    await waitFor(() =>
      expect(screen.getByTestId("motion-file-count")).toHaveTextContent("3"),
    );
  });
});
