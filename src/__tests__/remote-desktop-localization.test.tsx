import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { VideoOptions } from "@/components/video-options";
import { KeyboardOptions } from "@/components/keyboard-options";
import { LocaleContext } from "@/hooks/use-locale";
import { translate } from "@/lib/localization";
import { VIDEO_PROFILES } from "@/lib/video";

describe("Remote Desktop localization", () => {
  it("translates permission explanations and streaming profiles", () => {
    expect(translate("pl", "Keyboard and mouse")).toBe("Klawiatura i mysz");
    expect(translate("pl", "Connect to verified host")).toBe(
      "Połącz ze zweryfikowanym hostem",
    );
    for (const profile of VIDEO_PROFILES) {
      expect(translate("pl", profile.label)).not.toBe(profile.label);
      expect(translate("pl", profile.description)).not.toBe(
        profile.description,
      );
    }
    expect(translate("pl", "Untranslated device name")).toBe(
      "Untranslated device name",
    );
  });

  it("renders and changes the translated profile selector", () => {
    const change = vi.fn();
    render(
      <LocaleContext.Provider value={{ locale: "pl", setLocale: vi.fn() }}>
        <VideoOptions value="automatic" onChange={change} />
      </LocaleContext.Provider>,
    );
    const select = screen.getByRole("combobox");
    expect(screen.getByText("Profil przesyłania")).toBeTruthy();
    fireEvent.change(select, { target: { value: "highRefresh" } });
    expect(change).toHaveBeenCalledWith("highRefresh");
  });

  it("selects a keyboard mapping with translated guidance", () => {
    const change = vi.fn();
    render(
      <LocaleContext.Provider value={{ locale: "pl", setLocale: vi.fn() }}>
        <KeyboardOptions value="physical" onChange={change} />
      </LocaleContext.Provider>,
    );
    expect(screen.getByText("Mapowanie liter klawiatury")).toBeTruthy();
    fireEvent.change(screen.getByRole("combobox"), {
      target: { value: "qwertyToAzerty" },
    });
    expect(change).toHaveBeenCalledWith("qwertyToAzerty");
  });
});
