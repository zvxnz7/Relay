import { invoke } from "@tauri-apps/api/core";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { FilesPage } from "@/pages/files";
import { LocaleContext } from "@/hooks/use-locale";

interface TestSession {
  id: string;
  phase: string;
  files: boolean;
  host: boolean;
  peer: string;
  display: string;
}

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
  sessions: [] as TestSession[],
  failSend: false,
  sendError: "",
  stop: vi.fn(),
  run: vi.fn(),
}));

const first: TestSession = {
  id: "session-a",
  phase: "connected",
  files: true,
  host: false,
  peer: "peer-a",
  display: "Left display",
};
const second: TestSession = {
  id: "session-b",
  phase: "connected",
  files: true,
  host: false,
  peer: "peer-b",
  display: "Right display",
};

vi.mock("@tauri-apps/api/core", () => ({
  isTauri: () => true,
  invoke: vi.fn((command: string) => {
    if (command === "libraries_list") return Promise.resolve([]);
    if (command === "library_request")
      return Promise.resolve({ kind: "libraries", libraries: [] });
    if (command === "devices_list")
      return Promise.resolve([
        { deviceId: "peer-a", name: "Workstation A", trusted: true },
        { deviceId: "peer-b", name: "Workstation B", trusted: true },
      ]);
    if (command === "session_send_files")
      return drag.failSend
        ? Promise.reject({
            kind: "controller",
            message: drag.sendError || "Select up to 16 files",
          })
        : Promise.resolve();
    return Promise.reject(new Error("Unexpected command " + command));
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
  useSession: () => ({ live: drag.sessions, error: "", run: drag.run }),
}));

async function renderFiles(locale: "en" | "pl" = "en") {
  const content = (
    <MemoryRouter>
      <FilesPage />
    </MemoryRouter>
  );
  const view = render(
    locale === "pl" ? (
      <LocaleContext.Provider value={{ locale, setLocale: vi.fn() }}>
        {content}
      </LocaleContext.Provider>
    ) : (
      content
    ),
  );
  const zone = screen.getByRole("region", {
    name:
      locale === "pl" ? "Obszar upuszczania plików" : "Native file drop target",
  });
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
  return { ...view, zone };
}

function drop(paths: string[], x = 30, y = 40) {
  act(() =>
    drag.handler?.({ payload: { type: "drop", position: { x, y }, paths } }),
  );
}

function sends() {
  return vi
    .mocked(invoke)
    .mock.calls.filter(([name]) => name === "session_send_files");
}

describe("native file drops", () => {
  beforeEach(() => {
    drag.handler = undefined;
    drag.sessions = [first];
    drag.failSend = false;
    drag.sendError = "";
    drag.stop.mockClear();
    drag.run.mockReset();
    vi.mocked(invoke).mockClear();
  });

  it("queues the complete selection once for a single authorized session", async () => {
    const view = await renderFiles();
    const paths = ["C:\\one.txt", "C:\\two.txt"];
    drop(paths);
    await screen.findByText("Files queued for transfer");
    expect(sends()).toEqual([
      [
        "session_send_files",
        {
          id: "session-a",
          expectedPeer: "peer-a",
          paths,
        },
      ],
    ]);
    expect(screen.queryByRole("alertdialog")).toBeNull();
    view.unmount();
    expect(drag.stop).toHaveBeenCalledOnce();
  });

  it("ignores drops outside the target and reports backend rejection", async () => {
    await renderFiles();
    drop(["/a"], 1, 1);
    expect(sends()).toHaveLength(0);
    drag.failSend = true;
    drop(["/a"]);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Select up to 16 files",
    );
  });

  it("explains a peer change rejected by the backend", async () => {
    await renderFiles();
    drag.failSend = true;
    drag.sendError =
      "controller error: File destination changed. Select the destination again.";
    drop(["/tmp/private"]);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The selected session changed or disconnected. Choose the destination again.",
    );
  });

  it("labels the confirmation and restores focus in Polish", async () => {
    drag.sessions = [first, second];
    const user = userEvent.setup();
    const { zone } = await renderFiles("pl");
    expect(
      screen.getByRole("combobox", { name: "Sesja plików" }),
    ).toBeVisible();
    expect(screen.getByLabelText("Ścieżka lokalnego pliku")).toBeVisible();
    drop(["/tmp/private.txt"]);
    const dialog = screen.getByRole("alertdialog", {
      name: "Wybierz miejsce docelowe plików",
    });
    const destination = within(dialog).getByRole("combobox", {
      name: "Sesja docelowa",
    });
    await waitFor(() => expect(destination).toHaveFocus());
    expect(
      within(dialog).getByRole("button", { name: "Potwierdź i wyślij" }),
    ).toBeDisabled();
    await user.click(within(dialog).getByRole("button", { name: "Anuluj" }));
    await waitFor(() => expect(zone).toHaveFocus());
    expect(sends()).toHaveLength(0);
  });

  it("requires a fresh destination choice and confirmation for multiple sessions", async () => {
    drag.sessions = [first, second];
    const user = userEvent.setup();
    await renderFiles();
    const paths = ["C:\\private\\report.txt", "/tmp/photo.png"];
    drop(paths);
    const dialog = screen.getByRole("alertdialog", {
      name: "Choose a file destination",
    });
    const destination = within(dialog).getByRole("combobox", {
      name: "Destination session",
    });
    const send = within(dialog).getByRole("button", {
      name: "Confirm and send",
    });
    await waitFor(() => expect(destination).toHaveFocus());
    expect(send).toBeDisabled();
    expect(within(dialog).getByText("report.txt")).toBeVisible();
    expect(within(dialog).getByText("photo.png")).toBeVisible();
    expect(sends()).toHaveLength(0);
    await within(dialog).findByRole("option", { name: /Workstation B/ });
    await user.selectOptions(destination, "session-b");
    expect(within(dialog).getByText(/Peer fingerprint: peer-b/)).toBeVisible();
    expect(sends()).toHaveLength(0);
    await user.click(send);
    await screen.findByText("Files queued for transfer");
    expect(sends()).toEqual([
      [
        "session_send_files",
        {
          id: "session-b",
          expectedPeer: "peer-b",
          paths,
        },
      ],
    ]);
  });

  it("never sends to a reused session ID after the selected peer changes", async () => {
    drag.sessions = [first, second];
    const user = userEvent.setup();
    const view = await renderFiles();
    drop(["/tmp/private.txt"]);
    const dialog = screen.getByRole("alertdialog");
    await user.selectOptions(within(dialog).getByRole("combobox"), "session-b");
    drag.sessions = [first, { ...second, peer: "replacement-peer" }];
    view.rerender(
      <MemoryRouter>
        <FilesPage />
      </MemoryRouter>,
    );
    expect(within(dialog).getByRole("alert")).toHaveTextContent(
      /changed or disconnected/,
    );
    expect(
      within(dialog).getByRole("button", { name: "Confirm and send" }),
    ).toBeDisabled();
    expect(sends()).toHaveLength(0);
  });

  it("preserves a pending selection and restores focus on cancellation", async () => {
    drag.sessions = [first, second];
    const user = userEvent.setup();
    const { zone } = await renderFiles();
    drop(["/tmp/first"]);
    const dialog = screen.getByRole("alertdialog");
    drop(["/tmp/second"]);
    expect(within(dialog).getByRole("alert")).toHaveTextContent(
      /waiting for confirmation/,
    );
    expect(within(dialog).getByText("first")).toBeVisible();
    expect(within(dialog).queryByText("second")).toBeNull();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(zone).toHaveFocus());
    expect(sends()).toHaveLength(0);
  });

  it("rejects oversized drops before sending", async () => {
    await renderFiles();
    drop(Array.from({ length: 17 }, (_, index) => "/tmp/" + index));
    expect(
      await screen.findByText("Select between 1 and 16 local files."),
    ).toBeVisible();
    expect(sends()).toHaveLength(0);
  });

  it("keeps the confirmation open when all destinations disconnect", async () => {
    drag.sessions = [first, second];
    const user = userEvent.setup();
    const view = await renderFiles();
    drop(["/tmp/file"]);
    const dialog = screen.getByRole("alertdialog");
    await user.selectOptions(within(dialog).getByRole("combobox"), "session-a");
    drag.sessions = [];
    view.rerender(
      <MemoryRouter>
        <FilesPage />
      </MemoryRouter>,
    );
    expect(
      within(dialog).getByText(/No file-enabled sessions remain/),
    ).toBeVisible();
    expect(
      within(dialog).getByRole("button", { name: "Confirm and send" }),
    ).toBeDisabled();
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(sends()).toHaveLength(0);
  });

  it("clears the visible manual path when a session ID is reused", async () => {
    drag.sessions = [first, second];
    const user = userEvent.setup();
    const view = await renderFiles();
    await user.selectOptions(
      screen.getByRole("combobox", { name: "File session" }),
      "session-b",
    );
    await user.type(
      screen.getByLabelText("Local file path"),
      "/tmp/private.txt",
    );
    drag.sessions = [first, { ...second, peer: "replacement-peer" }];
    view.rerender(
      <MemoryRouter>
        <FilesPage />
      </MemoryRouter>,
    );
    expect(screen.getByLabelText("Local file path")).toHaveValue("");
    expect(screen.getByRole("button", { name: "Send file" })).toBeDisabled();
    expect(drag.run).not.toHaveBeenCalled();
  });

  it("binds a manually entered file to the selected peer as well", async () => {
    drag.sessions = [first, second];
    drag.run.mockResolvedValue(true);
    const user = userEvent.setup();
    await renderFiles();
    await user.selectOptions(
      screen.getByRole("combobox", { name: "File session" }),
      "session-b",
    );
    await user.type(screen.getByLabelText("Local file path"), "/tmp/file.txt");
    await user.click(screen.getByRole("button", { name: "Send file" }));
    expect(drag.run).toHaveBeenCalledWith("session_send_file", {
      id: "session-b",
      expectedPeer: "peer-b",
      path: "/tmp/file.txt",
    });
  });
});
