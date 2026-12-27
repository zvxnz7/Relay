import { render, screen, cleanup } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { LocaleProvider } from "@/components/locale-provider";
import { LanguagePicker } from "@/components/language-picker";
import { PageHeader } from "@/components/layout/page-header";
import { LOCALE_KEY, readLocale, translate } from "@/lib/localization";
import { exportSettings, importSettings } from "@/lib/settings-transfer";
import { diagnosticReport } from "@/lib/diagnostics";

beforeEach(() => localStorage.removeItem(LOCALE_KEY));
afterEach(() => {
  cleanup();
  localStorage.removeItem(LOCALE_KEY);
});

describe("language preferences", () => {
  it("persists Polish and updates the document and interface", async () => {
    const user = userEvent.setup();
    render(
      <LocaleProvider>
        <LanguagePicker />
        <PageHeader title="Devices" />
      </LocaleProvider>,
    );
    expect(screen.getByRole("heading", { name: "Devices" })).toBeVisible();
    await user.click(screen.getByRole("radio", { name: "Polish" }));
    expect(screen.getByRole("heading", { name: "Urządzenia" })).toBeVisible();
    expect(document.documentElement.lang).toBe("pl");
    expect(readLocale(localStorage)).toBe("pl");
    expect(localStorage.getItem(LOCALE_KEY)).toBe("pl");
  });
  it("preserves untranslated user text and falls back safely", () => {
    expect(translate("pl", "  Devices  ")).toBe("  Urządzenia  ");
    expect(translate("pl", "My personal host")).toBe("My personal host");
    expect(
      readLocale({
        getItem: () => {
          throw new Error("unavailable");
        },
      }),
    ).toBe("en");
  });
});

describe("portable settings", () => {
  it("exports only allowed preferences and migrates version zero", () => {
    const exported = exportSettings("light", "pl");
    expect(JSON.parse(exported)).toEqual({
      version: 1,
      theme: "light",
      locale: "pl",
    });
    expect(importSettings(exported)).toEqual({
      version: 1,
      theme: "light",
      locale: "pl",
    });
    expect(
      importSettings('{"version":0,"theme":"system","language":"en"}'),
    ).toEqual({ version: 1, theme: "system", locale: "en" });
  });
  it("rejects unknown fields, unsupported versions and oversized input", () => {
    for (const raw of [
      '{"version":1,"theme":"dark","locale":"en","token":"secret"}',
      '{"version":2,"theme":"dark","locale":"en"}',
      '{"version":1,"theme":"dark","locale":"de"}',
      '{"version":1,"theme":"dark","locale":"en","__proto__":{}}',
      "ż".repeat(3000),
      "invalid",
    ])
      expect(() => importSettings(raw)).toThrow();
  });
});

describe("diagnostic report", () => {
  it("only includes the narrow allowlist, without hostnames or arbitrary strings", () => {
    const report = diagnosticReport(
      {
        name: "Relay",
        version: "0.1.0",
        os: "windows",
        arch: "x86_64",
        hostname: "private-host",
      },
      { displays: 2, fileChunkBytes: 1024, clipboardBytes: 4096 },
      "pl",
      "dark",
    );
    expect(report).not.toContain("private-host");
    expect(JSON.parse(report)).toEqual({
      schema: 1,
      application: "Relay",
      version: "0.1.0",
      platform: "windows",
      architecture: "x86_64",
      locale: "pl",
      theme: "dark",
      displays: 2,
      fileChunkBytes: 1024,
      clipboardBytes: 4096,
    });
  });
});
