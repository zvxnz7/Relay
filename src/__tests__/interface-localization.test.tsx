import { render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { AudioOptionsPanel } from "@/components/audio-options";
import { LocaleContext } from "@/hooks/use-locale";
import { DEFAULT_AUDIO } from "@/lib/audio";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn().mockResolvedValue([]),
}));

describe("management control localization", () => {
  it("translates audio controls while leaving device values unchanged", async () => {
    render(
      <LocaleContext.Provider value={{ locale: "pl", setLocale: vi.fn() }}>
        <AudioOptionsPanel
          host={false}
          microphone={false}
          value={DEFAULT_AUDIO}
          onChange={vi.fn()}
        />
      </LocaleContext.Provider>,
    );
    expect(screen.getByText("Urządzenie odtwarzania")).toBeVisible();
    expect(screen.getByRole("option", { name: "Wysoka jakość" })).toHaveValue(
      "high",
    );
    expect(screen.getByText(/Głośność odtwarzania/)).toBeVisible();
  });
});
