import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { ProcessPanel } from "@/components/process-panel";
import { PowerPanel } from "@/components/power-panel";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

describe("remote management controls", () => {
  beforeEach(() => vi.mocked(invoke).mockReset());

  it("filters processes and confirms the selected creation token before termination", async () => {
    vi.mocked(invoke).mockImplementation(async (_command, args) => {
      if (args && "request" in args && args.request === "processes")
        return {
          processes: {
            truncated: false,
            processes: [
              {
                pid: 20,
                name: "worker",
                cpuPercent: 4,
                memory: 1024,
                started: "000000000000000a",
              },
              {
                pid: 21,
                name: "editor",
                cpuPercent: 2,
                memory: 2048,
                started: null,
              },
            ],
          },
        };
      return "completed";
    });
    render(<ProcessPanel peer="peer" endpoint="127.0.0.1:51820" />);
    fireEvent.click(screen.getByText("Refresh processes"));
    await screen.findByText("worker");
    fireEvent.change(screen.getByLabelText("Filter processes"), {
      target: { value: "worker" },
    });
    expect(screen.queryByText("editor")).not.toBeInTheDocument();
    fireEvent.click(screen.getByText("Terminate"));
    expect(vi.mocked(invoke).mock.calls).toHaveLength(1);
    fireEvent.click(screen.getByText("Confirm termination"));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("management_request", {
        peer: "peer",
        endpoint: "127.0.0.1:51820",
        request: { terminateProcess: { pid: 20, started: "000000000000000a" } },
      }),
    );
  });

  it("requires confirmation and validates scheduled power delays", async () => {
    vi.mocked(invoke).mockImplementation(async (_command, args) => {
      if (args && "request" in args && args.request === "powerCapabilities")
        return {
          powerCapabilities: {
            capabilities: [
              { action: "sleep", available: true, detail: "Supported" },
            ],
          },
        };
      if (args && "request" in args && args.request === "scheduledPower")
        return { scheduledPower: { operations: [] } };
      return {
        powerScheduled: {
          operation: {
            id: 1,
            action: "sleep",
            executeAt: 2000000000,
            status: "pending",
            detail: null,
          },
        },
      };
    });
    render(<PowerPanel peer="peer" endpoint="127.0.0.1:51820" />);
    fireEvent.click(screen.getByText("Check power support"));
    await screen.findByText("sleep · Supported · Supported");
    fireEvent.change(screen.getByText("Immediately").parentElement!, {
      target: { value: "scheduled" },
    });
    fireEvent.change(screen.getByLabelText("Delay in seconds"), {
      target: { value: "1" },
    });
    fireEvent.click(screen.getByText("Sleep"));
    fireEvent.click(screen.getByText("Confirm"));
    expect(
      await screen.findByText("Enter a delay from 10 to 86,400 seconds."),
    ).toBeVisible();
    fireEvent.change(screen.getByLabelText("Delay in seconds"), {
      target: { value: "60" },
    });
    fireEvent.click(screen.getByText("Confirm"));
    await waitFor(() =>
      expect(invoke).toHaveBeenCalledWith("management_request", {
        peer: "peer",
        endpoint: "127.0.0.1:51820",
        request: { schedulePower: { action: "sleep", delaySeconds: 60 } },
      }),
    );
  });
});
