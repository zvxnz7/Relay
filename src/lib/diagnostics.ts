import type { AppInfo, NativeReport } from "@/lib/tauri";
import type { Locale } from "@/lib/localization";
import type { ThemePreference } from "@/lib/settings-transfer";

/** A deliberately narrow diagnostic schema. Do not spread backend responses here. */
export function diagnosticReport(
  info: AppInfo,
  native: NativeReport,
  locale: Locale,
  theme: string | undefined,
) {
  const platform = ["windows", "linux"].includes(info.os) ? info.os : "other";
  const arch = ["x86_64", "aarch64", "x86", "arm"].includes(info.arch)
    ? info.arch
    : "other";
  const version = /^[0-9]+\.[0-9]+\.[0-9]+(?:-[a-zA-Z0-9.-]{1,32})?$/.test(
    info.version,
  )
    ? info.version
    : "unknown";
  const appearance: ThemePreference =
    theme === "light" || theme === "system" ? theme : "dark";
  const count = (value: number) =>
    Number.isSafeInteger(value) && value >= 0 ? value : null;
  return JSON.stringify(
    {
      schema: 1,
      application: "Relay",
      version,
      platform,
      architecture: arch,
      locale,
      theme: appearance,
      displays: count(native.displays),
      fileChunkBytes: count(native.fileChunkBytes),
      clipboardBytes: count(native.clipboardBytes),
    },
    null,
    2,
  );
}
