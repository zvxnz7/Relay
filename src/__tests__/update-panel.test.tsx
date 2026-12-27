import { invoke } from "@tauri-apps/api/core";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { UpdatePanel } from "@/components/update-panel";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(() => Promise.resolve(() => {})),
}));

const ready = {
  configured: true,
  reason: null,
  automatic: true,
  phase: "ready",
  version: "0.2.0",
  failure: null,
};

describe("application updates", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("explains why an unconfigured build cannot check", async () => {
    vi.mocked(invoke).mockResolvedValue({
      ...ready,
      configured: false,
      reason: "This build has no signed update channel configured.",
      phase: "idle",
    });
    render(<UpdatePanel />);
    expect(await screen.findByText(/no signed update channel/)).toBeVisible();
    expect(
      screen.getByRole("button", { name: "Check for updates" }),
    ).toBeDisabled();
  });

  it("reports installation errors and preserves the verified update", async () => {
    vi.mocked(invoke).mockImplementation((command) =>
      command === "updates_get"
        ? Promise.resolve(ready)
        : Promise.reject({ message: "Stop active sessions first" }),
    );
    render(<UpdatePanel />);
    await userEvent.click(
      await screen.findByRole("button", { name: "Install and restart" }),
    );
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Stop active sessions first",
    );
    expect(screen.getByText(/0.2.0 is verified/)).toBeVisible();
  });
});
