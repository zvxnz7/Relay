import type { Locale } from "@/lib/localization";

export type ThemePreference = "dark" | "light" | "system";
export interface PortableSettings {
  version: 1;
  theme: ThemePreference;
  locale: Locale;
}

const themes: readonly string[] = ["dark", "light", "system"];
const locales: readonly string[] = ["en", "pl"];

/** Export only explicitly allowlisted preferences. Never include trust or credentials. */
export function exportSettings(
  theme: string | undefined,
  locale: Locale,
): string {
  const settings: PortableSettings = {
    version: 1,
    theme: themes.includes(theme ?? "") ? (theme as ThemePreference) : "dark",
    locale,
  };
  return JSON.stringify(settings, null, 2);
}

/** Parse bounded, strict settings documents and migrate the v0 language field. */
export function importSettings(raw: string): PortableSettings {
  if (new TextEncoder().encode(raw).byteLength > 4096)
    throw new Error("Settings file exceeds 4 KiB.");
  let data: unknown;
  try {
    data = JSON.parse(raw);
  } catch {
    throw new Error("Invalid settings JSON.");
  }
  if (!data || typeof data !== "object" || Array.isArray(data))
    throw new Error("Invalid settings document.");
  const value = data as Record<string, unknown>;
  const keys =
    value.version === 0
      ? ["version", "theme", "language"]
      : ["version", "theme", "locale"];
  if (
    (value.version !== 0 && value.version !== 1) ||
    Object.keys(value).some((key) => !keys.includes(key))
  )
    throw new Error("Unsupported settings version or fields.");
  const locale = value.version === 0 ? value.language : value.locale;
  if (
    typeof value.theme !== "string" ||
    !themes.includes(value.theme) ||
    typeof locale !== "string" ||
    !locales.includes(locale)
  )
    throw new Error("Invalid theme or language.");
  return {
    version: 1,
    theme: value.theme as ThemePreference,
    locale: locale as Locale,
  };
}
