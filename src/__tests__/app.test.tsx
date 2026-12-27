import { invoke } from "@tauri-apps/api/core";
import { availableMonitors } from "@tauri-apps/api/window";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "@/App";
import { NAV_SECTIONS } from "@/lib/nav";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn((command: string) => {
    if (command === "session_status")
      return Promise.resolve({ phase: "idle", fingerprint: "a".repeat(64) });
    if (command === "session_displays")
      return Promise.resolve([
        {
          id: "screen",
          label: "Panel",
          x: -1920,
          y: 0,
          width: 1920,
          height: 1080,
        },
      ]);
    if (command === "app_info") {
      return Promise.resolve({
        name: "Relay",
        version: "0.1.0-test",
        os: "windows",
        arch: "x86_64",
        hostname: "TEST-PC",
      });
    }
    return Promise.reject(new Error(`unknown command: ${command}`));
  }),
}));

vi.mock("@tauri-apps/api/window", () => ({
  availableMonitors: vi.fn(() => Promise.resolve([])),
}));

describe("Relay application shell", () => {
  beforeEach(() => {
    window.history.replaceState(null, "", "#/overview");
  });

  it("opens each sidebar destination and highlights the current link", async () => {
    const user = userEvent.setup();
    render(<App />);
    for (const { label, path } of NAV_SECTIONS.flatMap(
      (section) => section.items,
    )) {
      const link = screen.getByRole("link", { name: label });
      await user.click(link);
      expect(
        await screen.findByRole("heading", { name: label, level: 1 }),
      ).toBeVisible();
      expect(link).toHaveAttribute("aria-current", "page");
      expect(window.location.hash).toBe("#" + path);
    }
  });

  it("recovers from an unknown URL", async () => {
    window.history.replaceState(null, "", "#/missing");
    const user = userEvent.setup();
    render(<App />);
    await user.click(screen.getByRole("link", { name: "Back to Overview" }));
    expect(await screen.findByText("TEST-PC")).toBeVisible();
  });

  it("shows a serialized command failure", async () => {
    vi.mocked(invoke).mockRejectedValueOnce({
      kind: "hostname",
      message: "Hostname unavailable",
    });
    render(<App />);
    expect(await screen.findByText("Hostname unavailable")).toBeVisible();
  });

  it("shows monitor errors separately from an empty list", async () => {
    window.history.replaceState(null, "", "#/displays");
    vi.mocked(availableMonitors).mockRejectedValueOnce("Access denied");
    render(<App />);
    expect(await screen.findByText("Access denied")).toBeVisible();
    expect(screen.queryByText("No monitors detected")).toBeNull();
  });

  it("only checks native modules on request and supports retry", async () => {
    window.history.replaceState(null, "", "#/settings");
    const user = userEvent.setup();
    vi.mocked(invoke).mockClear();
    render(<App />);
    await screen.findByText("TEST-PC");
    expect(invoke).not.toHaveBeenCalledWith("native_report");
    const button = screen.getByRole("button", { name: "Check this computer" });
    vi.mocked(invoke).mockRejectedValueOnce({ message: "Layout unavailable" });
    await user.click(button);
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Layout unavailable",
    );
    vi.mocked(invoke).mockResolvedValueOnce({
      displays: 2,
      fileChunkBytes: 4194304,
      clipboardBytes: 16777216,
    });
    await user.click(button);
    expect(invoke).toHaveBeenLastCalledWith("native_report");
    expect(await screen.findByText("4 MiB")).toBeVisible();
    expect(screen.getByText("16 MiB")).toBeVisible();
  });

  it("requires another fingerprint and a selected display and defaults to view only", async () => {
    window.history.replaceState(null, "", "#/remote-desktop");
    const user = userEvent.setup();
    render(<App />);
    const start = await screen.findByRole("button", {
      name: "Connect to verified host",
    });
    expect(start).toBeDisabled();
    await user.click(
      await screen.findByRole("button", { name: "Display 1 Panel" }),
    );
    await user.type(
      screen.getByLabelText("Host IP address and port"),
      "127.0.0.1:51821",
    );
    const peer = screen.getByLabelText("Other computer’s fingerprint");
    await user.type(peer, "a".repeat(64));
    expect(start).toBeDisabled();
    await user.clear(peer);
    await user.type(peer, "b".repeat(64));
    await user.click(start);
    expect(invoke).toHaveBeenCalledWith("session_start", {
      request: {
        address: "127.0.0.1:51821",
        display: "screen",
        host: false,
        peer: "b".repeat(64),
        control: false,
        clipboard: false,
        files: false,
      },
    });
  });
  it("renders every navigation entry", () => {
    render(<App />);
    const labels = NAV_SECTIONS.flatMap((section) =>
      section.items.map((item) => item.label),
    );
    expect(labels).toHaveLength(9);
    for (const label of labels) {
      expect(screen.getByRole("link", { name: label })).toBeInTheDocument();
    }
  });

  it("opens on Overview and shows real host information", async () => {
    render(<App />);
    expect(
      await screen.findByRole("heading", { name: "Overview" }),
    ).toBeInTheDocument();
    expect(await screen.findByText("TEST-PC")).toBeInTheDocument();
  });

  it("navigates to Devices and shows the paired-devices empty state", async () => {
    const user = userEvent.setup();
    render(<App />);

    await user.click(screen.getByRole("link", { name: "Devices" }));

    expect(
      await screen.findByRole("heading", { name: "Devices" }),
    ).toBeInTheDocument();
    expect(await screen.findByText("No devices paired")).toBeInTheDocument();
  });
});
