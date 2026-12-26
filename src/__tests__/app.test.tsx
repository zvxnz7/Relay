import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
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
