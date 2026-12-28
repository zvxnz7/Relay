import { describe, expect, it } from "vitest";
import { relayId, validRelayId } from "@/lib/device-id";

describe("Relay IDs", () => {
  it("formats a fingerprint as a short lookup hint", () => {
    const fingerprint = "abcd1234ef56" + "0".repeat(52);
    expect(relayId(fingerprint)).toBe("ABCD-1234-EF56");
    expect(validRelayId(relayId(fingerprint))).toBe(true);
    expect(validRelayId(fingerprint)).toBe(true);
  });

  it("rejects incomplete or non-hexadecimal IDs", () => {
    expect(validRelayId("ABCD-1234")).toBe(false);
    expect(validRelayId("ABCD-1234-EF5Z")).toBe(false);
  });
});
