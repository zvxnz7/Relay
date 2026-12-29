import { describe, expect, it } from "vitest";
import { resolveTarget } from "@/lib/connect-target";
import { relayId } from "@/lib/device-id";
import type { DeviceView } from "@/lib/tauri";

const pc: DeviceView = {
  deviceId: "a".repeat(64),
  name: "Test",
  os: "linux",
  arch: "x86_64",
  agentVersion: "1",
  endpoint: "192.168.1.1:51820",
  trusted: true,
  state: "discovered",
};

describe("Quick connect", () => {
  it("rejects ambiguous public IDs and shared addresses", () => {
    const devices = [pc, { ...pc, deviceId: "a".repeat(12) + "b".repeat(52) }];
    for (const value of [
      relayId(pc.deviceId),
      pc.deviceId.slice(0, 12),
      "192.168.1.1",
    ]) {
      expect(resolveTarget(value, devices).error).toMatch(/More than one/);
    }
    expect(resolveTarget(pc.deviceId.toUpperCase(), devices).device).toBe(pc);
  });
  it("rejects this computer’s own ID", () => {
    expect(resolveTarget(relayId(pc.deviceId), [], pc.deviceId).error).toMatch(
      /your own/,
    );
  });
  it("preserves explicit ports and never resolves a transient tunnel by address", () => {
    expect(resolveTarget("192.168.1.1", [{ ...pc, internet: true }])).toEqual({
      address: pc.endpoint,
    });
    expect(resolveTarget("[fd00::1]:54321", [])).toEqual({
      address: "[fd00::1]:54321",
    });
    expect(resolveTarget("[fd00::1]", [])).toEqual({
      address: "[fd00::1]:51820",
    });
    expect(resolveTarget("https://example.com", []).error).toBeTruthy();
  });
});
