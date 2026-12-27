import { invoke } from "@tauri-apps/api/core";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { ServerPanel } from "@/components/server-panel";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@/components/terminal-workspace", () => ({
  TerminalWorkspace: () => null,
}));

describe("server administration", () => {
  beforeEach(() => {
    localStorage.clear();
    vi.mocked(invoke).mockReset();
  });
  it("requires confirmation before changing a container", async () => {
    vi.mocked(invoke)
      .mockResolvedValueOnce({
        administration: {
          result: {
            items: {
              items: [{ id: "abc", name: "web", state: "Up", detail: "nginx" }],
            },
          },
        },
      })
      .mockResolvedValueOnce({ administration: { result: "completed" } });
    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <ServerPanel
          peer="peer"
          endpoint="127.0.0.1:1234"
          deviceName="Server"
        />
      </MemoryRouter>,
    );
    await user.click(screen.getByRole("button", { name: "List" }));
    await screen.findByText("web");
    await user.click(screen.getByRole("button", { name: "stop" }));
    expect(invoke).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole("button", { name: "Confirm" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
    expect(invoke).toHaveBeenLastCalledWith("management_request", {
      peer: "peer",
      endpoint: "127.0.0.1:1234",
      request: {
        administration: {
          request: {
            act: {
              kind: "containers",
              id: "abc",
              action: "stop",
              confirmed: true,
            },
          },
        },
      },
    });
  });
  it("persists device groups independently", async () => {
    const user = userEvent.setup();
    render(
      <MemoryRouter>
        <ServerPanel
          peer="peer"
          endpoint="127.0.0.1:1234"
          deviceName="Server"
        />
      </MemoryRouter>,
    );
    await user.type(
      screen.getByRole("textbox", { name: "Device group" }),
      "Home",
    );
    const saved = JSON.parse(localStorage.getItem("relay.server.peer") ?? "{}");
    expect(saved).toMatchObject({ name: "Server", group: "Home" });
  });
});
