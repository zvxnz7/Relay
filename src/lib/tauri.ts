import { invoke } from "@tauri-apps/api/core";
import { availableMonitors, type Monitor } from "@tauri-apps/api/window";

/**
 * Static information about the Relay application and the machine it runs on.
 * Mirrors the Rust `AppInfo` struct in `src-tauri/src/commands/app.rs`.
 */
export interface AppInfo {
  name: string;
  version: string;
  os: string;
  arch: string;
  hostname: string;
}

/** True when running inside the Tauri webview (as opposed to a plain browser). */
export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/** Fetches application/host information from the Rust backend. */
export function fetchAppInfo(): Promise<AppInfo> {
  return invoke<AppInfo>("app_info");
}

/** Lists the physical monitors attached to this machine. */
export function fetchMonitors(): Promise<Monitor[]> {
  return availableMonitors();
}
