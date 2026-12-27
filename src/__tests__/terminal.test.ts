import { describe, expect, it } from "vitest";
import { terminalChunks } from "@/lib/terminal";

describe("terminal input", () => {
  it("preserves Unicode and control sequences within the wire limit", () => {
    const text = "żółć🙂".repeat(1500) + "\u001b[1;1R";
    const chunks = terminalChunks(text);
    expect(chunks.join("")).toBe(text);
    expect(
      chunks.every((part) => new TextEncoder().encode(part).length <= 4096),
    ).toBe(true);
    expect(terminalChunks("")).toEqual([]);
  });
});
