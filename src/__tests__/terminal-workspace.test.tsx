import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { TerminalWorkspace } from "@/components/terminal-workspace";

type Callback = (event: { payload: unknown }) => void;
const fake = vi.hoisted(() => ({
  listeners: new Map<string, Callback>(),
  terminals: [] as unknown[],
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, callback: Callback) => {
    fake.listeners.set(name, callback);
    return () => fake.listeners.delete(name);
  },
}));
vi.mock("@xterm/addon-fit", () => ({
  FitAddon: class {
    fit() {}
  },
}));
vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    options = { theme: {} };
    write = vi.fn();
    dispose = vi.fn();
    focus = vi.fn();
    open() {}
    loadAddon() {}
    input?: (data: string) => void;
    resize?: (size: { rows: number; cols: number }) => void;
    constructor() {
      fake.terminals.push(this);
    }
    onData(callback: (data: string) => void) {
      this.input = callback;
      return { dispose() {} };
    }
    onResize(callback: (size: { rows: number; cols: number }) => void) {
      this.resize = callback;
      return { dispose() {} };
    }
  },
}));

describe("interactive terminal tabs", () => {
  beforeEach(() => {
    fake.listeners.clear();
    fake.terminals.length = 0;
    let id = 0;
    vi.mocked(invoke)
      .mockReset()
      .mockImplementation(async (command) =>
        command === "terminal_start" ? ++id : undefined,
      );
    vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
    vi.stubGlobal(
      "ResizeObserver",
      class {
        observe() {}
        disconnect() {}
      },
    );
  });
  afterEach(() => {
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("routes bytes, input and resize to the matching tab and closes sessions", async () => {
    const view = render(
      <TerminalWorkspace peer="peer" endpoint="127.0.0.1:51820" os="windows" />,
    );
    await waitFor(() =>
      expect(screen.getByText("Open terminal")).toBeEnabled(),
    );
    fireEvent.click(screen.getByText("Open terminal"));
    await screen.findByText("Terminal 1");
    fireEvent.click(screen.getByText("Open terminal"));
    await screen.findByText("Terminal 2");
    const first = fake.terminals[0] as {
      write: ReturnType<typeof vi.fn>;
      input: (data: string) => void;
      resize: (size: { rows: number; cols: number }) => void;
    };
    act(() => {
      fake.listeners.get("terminal-output")?.({
        payload: { id: 1, data: [27, 91, 109] },
      });
      first.input("hello");
      first.resize({ rows: 32, cols: 100 });
    });
    expect(first.write).toHaveBeenCalledWith(new Uint8Array([27, 91, 109]));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("terminal_resize", {
        id: 1,
        rows: 32,
        cols: 100,
      }),
    );
    expect(invoke).toHaveBeenCalledWith("terminal_send", {
      id: 1,
      data: "hello",
    });
    fireEvent.click(screen.getByLabelText("Close Terminal 1"));
    await waitFor(() =>
      expect(screen.queryByText("Terminal 1")).not.toBeInTheDocument(),
    );
    expect(invoke).toHaveBeenCalledWith("terminal_stop", { id: 1 });
    view.unmount();
    expect(invoke).toHaveBeenCalledWith("terminal_stop", { id: 2 });
  });
});
