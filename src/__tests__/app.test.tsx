import { invoke } from "@tauri-apps/api/core";
import { availableMonitors } from "@tauri-apps/api/window";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import App from "@/App";
import { NAV_SECTIONS } from "@/lib/nav";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn((command: string) => {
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
