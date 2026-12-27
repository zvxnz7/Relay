import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { BackgroundPanel } from "@/components/background-panel";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const initial = {
  launchAtLogin: false,
  keepRunning: false,
  startInTray: false,
  trayAvailable: true,
  settingsError: null,
};

describe("background settings", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
    vi.mocked(invoke).mockResolvedValue(initial);
  });

  it("requires explicit opt-in and only enables tray launch with prerequisites", async () => {
    render(<BackgroundPanel />);
    const login = await screen.findByRole("switch", {
      name: "Launch at login",
    });
    expect(
      screen.getByRole("switch", { name: "Start in the tray" }),
    ).toBeDisabled();
    expect(invoke).toHaveBeenCalledTimes(1);
    vi.mocked(invoke).mockResolvedValueOnce({
      ...initial,
      launchAtLogin: true,
    });
    fireEvent.click(login);
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("background_set", {
        options: {
          launchAtLogin: true,
          keepRunning: false,
          startInTray: false,
        },
      }),
    );
    expect(
      screen.getByRole("switch", { name: "Start in the tray" }),
    ).toBeDisabled();
  });

  it("shows failed settings changes without claiming they were saved", async () => {
    render(<BackgroundPanel />);
    const toggle = await screen.findByRole("switch", {
      name: "Keep running in the tray",
    });
    vi.mocked(invoke).mockRejectedValueOnce({ message: "Registration denied" });
    fireEvent.click(toggle);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Registration denied",
    );
    expect(toggle).not.toBeChecked();
  });
});
