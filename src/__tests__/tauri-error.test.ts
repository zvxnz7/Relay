import { describe, expect, it } from "vitest";
import { errorMessage } from "@/lib/tauri";
import { LOCALE_KEY } from "@/lib/localization";

describe("errorMessage", () => {
  it("preserves command, JavaScript and string errors", () => {
    expect(
      errorMessage({ kind: "controller", message: "Peer unavailable" }),
    ).toBe("Peer unavailable");
    expect(errorMessage(new Error("Connection timed out"))).toBe(
      "Connection timed out",
    );
    expect(errorMessage("Permission denied")).toBe("Permission denied");
  });

  it("provides a useful fallback without exposing arbitrary object fields", () => {
    for (const error of [undefined, null, "", { token: "secret" }]) {
      expect(errorMessage(error)).toContain("create a diagnostic report");
      expect(errorMessage(error)).not.toContain("secret");
      expect(errorMessage(error)).not.toContain("[object Object]");
    }
  });

  it("localizes the fallback using the saved language", () => {
    window.localStorage.setItem(LOCALE_KEY, "pl");
    try {
      expect(errorMessage(null)).toContain("raport diagnostyczny");
    } finally {
      window.localStorage.removeItem(LOCALE_KEY);
    }
  });
});
