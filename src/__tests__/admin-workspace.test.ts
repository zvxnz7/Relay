import { describe, expect, it } from "vitest";
import {
  addSample,
  EMPTY_WORKSPACE,
  limit,
  parseWorkspace,
  validShortcut,
  type AdminWorkspace,
} from "@/lib/admin-workspace";
import { listing } from "@/lib/administration";

const peer = "a".repeat(64);
const workspace: AdminWorkspace = {
  ...EMPTY_WORKSPACE,
  devices: [{ peer, group: "", monitor: true, cpuLimit: 80, memoryLimit: 90 }],
};

describe("administration workspace", () => {
  it("only records opted-in devices and alerts on threshold crossings", () => {
    const sample = { time: 1, cpu: 85, memory: 50, disk: null };
    expect(addSample(EMPTY_WORKSPACE, peer, sample)).toBe(EMPTY_WORKSPACE);
    const first = addSample(workspace, peer, sample);
    expect(first.alerts).toHaveLength(1);
    const second = addSample(first, peer, { ...sample, time: 2 });
    expect(second.alerts).toHaveLength(1);
    const recovered = addSample(second, peer, { ...sample, time: 3, cpu: 20 });
    expect(
      addSample(recovered, peer, { ...sample, time: 4 }).alerts,
    ).toHaveLength(2);
    let bounded = workspace;
    for (let i = 0; i < 140; i++)
      bounded = addSample(bounded, peer, { ...sample, time: i });
    expect(bounded.history[peer]).toHaveLength(120);
  });

  it("validates stored settings and rejects terminal control characters", () => {
    expect(parseWorkspace(JSON.stringify(workspace))).toEqual(workspace);
    expect(() => parseWorkspace('{"version":2}')).toThrow();
    expect(() =>
      parseWorkspace(
        JSON.stringify({ ...workspace, devices: [{ peer: "bad" }] }),
      ),
    ).toThrow();
    expect(validShortcut("Status", "systemctl status nginx")).toBe(true);
    expect(validShortcut("Status", "echo safe\necho unsafe")).toBe(false);
    expect(validShortcut("Status", "echo \u001b[2J")).toBe(false);
    expect(limit(200)).toBe(100);
    expect(listing("systemd")).toEqual({ services: { engine: "systemd" } });
  });
});
