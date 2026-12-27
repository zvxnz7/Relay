import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { invoke } from "@tauri-apps/api/core";
import { ServerAdministration } from "@/components/server-administration";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const id = "a".repeat(64);

describe("server administration", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    vi.mocked(invoke).mockResolvedValue({
      administration: {
        response: {
          containers: {
            truncated: false,
            containers: [
              {
                id,
                name: "web",
                image: "web:1",
                state: "running",
                status: "Up",
                project: null,
                cpuPercent: 1,
                memoryPercent: 2,
              },
            ],
          },
        },
      },
    });
  });
  it("requires confirmation before sending a container action", async () => {
    const user = userEvent.setup();
    render(
      <ServerAdministration
        peer="peer"
        endpoint="127.0.0.1:51820"
        os="linux"
      />,
    );
    await user.click(screen.getByRole("button", { name: "Load resources" }));
    await user.click(await screen.findByText("web · Up"));
    await user.click(screen.getByRole("button", { name: "Stop" }));
    expect(invoke).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole("button", { name: "Confirm" }));
    expect(invoke).toHaveBeenCalledWith(
      "management_request",
      expect.objectContaining({
        request: {
          administration: {
            request: {
              control: {
                engine: "docker",
                name: id,
                action: "stop",
                confirmed: true,
              },
            },
          },
        },
      }),
    );
  });

  it("shows the service activated by a Linux timer before confirmation", async () => {
    vi.mocked(invoke).mockResolvedValue({
      administration: {
        response: {
          tasks: {
            tasks: [{ name: "backup.timer", state: "Triggers backup.service" }],
            truncated: false,
          },
        },
      },
    });
    const user = userEvent.setup();
    render(
      <ServerAdministration
        peer="peer"
        endpoint="127.0.0.1:51820"
        os="linux"
      />,
    );
    await user.selectOptions(
      screen.getByLabelText("Administration resource"),
      "scheduledTasks",
    );
    await user.click(screen.getByRole("button", { name: "Load resources" }));
    await user.click(await screen.findByRole("button", { name: "Run" }));
    expect(
      screen.getByText("Confirm Run backup.service via backup.timer?"),
    ).toBeInTheDocument();
    expect(invoke).toHaveBeenCalledTimes(1);
    await user.click(screen.getByRole("button", { name: "Confirm" }));
    expect(invoke).toHaveBeenCalledWith(
      "management_request",
      expect.objectContaining({
        request: {
          administration: {
            request: { runTask: { name: "backup.timer", confirmed: true } },
          },
        },
      }),
    );
  });
});
