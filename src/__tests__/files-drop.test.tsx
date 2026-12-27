import { invoke } from "@tauri-apps/api/core";
import { act, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { FilesPage } from "@/pages/files";

const drag = vi.hoisted(() => ({
  handler: undefined as
    | ((event: {
        payload: {
          type: "drop";
          position: { x: number; y: number };
          paths: string[];
        };
      }) => void)
    | undefined,
  stop: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: vi.fn((command: string) => {
    if (command === "libraries_list") return Promise.resolve([]);
    if (command === "library_request")
      return Promise.resolve({ kind: "libraries", libraries: [] });
    if (command === "session_send_files") return Promise.resolve();
    return Promise.reject(new Error(`Unexpected command ${command}`));
  }),
}));

vi.mock("@tauri-apps/api/webview", () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: (handler: typeof drag.handler) => {
      drag.handler = handler;
      return Promise.resolve(drag.stop);
    },
  }),
}));

vi.mock("@/hooks/use-session", () => ({
  useSession: () => ({
    live: [
      {
        id: "session-a",
        phase: "connected",
        files: true,
        host: false,
        peer: "Remote PC",
      },
    ],
    error: "",
    run: vi.fn(),
  }),
}));

async function renderFiles() {
  const view = render(
    <MemoryRouter>
      <FilesPage />
    </MemoryRouter>,
  );
  const zone = screen.getByLabelText("Local file path").parentElement!;
  vi.spyOn(zone, "getBoundingClientRect").mockReturnValue({
    x: 10,
    y: 20,
    left: 10,
    top: 20,
    right: 110,
    bottom: 120,
    width: 100,
    height: 100,
    toJSON: () => ({}),
  });
  await waitFor(() => expect(drag.handler).toBeDefined());
  return view;
}

describe("native file drops", () => {
  beforeEach(() => {
    drag.handler = undefined;
    drag.stop.mockClear();
    vi.mocked(invoke).mockClear();
  });

  it("queues the complete selection once for the selected session", async () => {
    const view = await renderFiles();
    const paths = ["C:\\one.txt", "C:\\two.txt"];
    act(() =>
      drag.handler?.({
        payload: { type: "drop", position: { x: 30, y: 40 }, paths },
      }),
    );
    await screen.findByText("Files queued for transfer");
    expect(invoke).toHaveBeenCalledWith("session_send_files", {
      id: "session-a",
      paths,
    });
    expect(
      vi
        .mocked(invoke)
        .mock.calls.filter(([name]) => name === "session_send_files"),
    ).toHaveLength(1);
    view.unmount();
    expect(drag.stop).toHaveBeenCalledOnce();
  });

  it("ignores drops outside the target and reports rejected selections", async () => {
    await renderFiles();
    act(() =>
      drag.handler?.({
        payload: { type: "drop", position: { x: 1, y: 1 }, paths: ["/a"] },
      }),
    );
    expect(invoke).not.toHaveBeenCalledWith(
      "session_send_files",
      expect.anything(),
    );
    vi.mocked(invoke).mockRejectedValueOnce(new Error("Select up to 16 files"));
    act(() =>
      drag.handler?.({
        payload: { type: "drop", position: { x: 30, y: 40 }, paths: ["/a"] },
      }),
    );
    expect(await screen.findByText("Select up to 16 files")).toBeVisible();
  });
});
