import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { availableMonitors, type Monitor } from "@tauri-apps/api/window";
import { readLocale, translate } from "@/lib/localization";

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

/** Rust commands reject with a serialized AppError, not an Error instance. */
export function errorMessage(error: unknown): string {
  if (
    typeof error === "object" &&
    error !== null &&
    "message" in error &&
    typeof error.message === "string" &&
    error.message.trim()
  ) {
    return error.message;
  }
  if (typeof error === "string" && error.trim()) return error;
  const fallback =
    "An unexpected error occurred. Try again or open Settings to create a diagnostic report.";
  try {
    return typeof window === "undefined"
      ? fallback
      : translate(readLocale(window.localStorage), fallback);
  } catch {
    return fallback;
  }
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

// ── Devices ─────────────────────────────────────────────────────────────────

/** Connection state of a discovered device; mirrors the Rust `ConnectionState`. */
export type ConnectionState =
  | "discovered"
  | "connecting"
  | "pairing"
  | "connected"
  | "reconnecting"
  | "failed";

/** UI-facing snapshot of one discovered device; mirrors the Rust `DeviceView`. */
export interface DeviceView {
  /** Stable device identifier (hex SHA-256 of the agent's SPKI). */
  deviceId: string;
  name: string;
  /** OS family key, e.g. `windows` or `linux`. */
  os: string;
  /** CPU architecture key, e.g. `x86_64`. */
  arch: string;
  /** Agent version string. */
  agentVersion: string;
  /** Current network endpoint of the agent, if known. */
  endpoint: string | null;
  internet?: boolean;
  /** Whether the controller holds a pinned identity for this device. */
  trusted: boolean;
  state: ConnectionState;
  /** Short-lived SAS confirmation code while pairing. */
  pairingCode?: string;
  /** Optional human-readable detail (failure reason, status note). */
  detail?: string;
}

/** Device lifecycle event emitted by the backend as `device-status`. */
export type DeviceEvent =
  | { kind: "added"; device: DeviceView }
  | { kind: "updated"; device: DeviceView }
  | { kind: "removed"; deviceId: string };

/** The current device list from the backend. */
export function fetchDevices(): Promise<DeviceView[]> {
  return invoke<DeviceView[]>("devices_list");
}

export function addDevice(address: string): Promise<string> {
  return invoke("devices_add", { address });
}

export function pairByDeviceId(
  deviceId: string,
  address?: string,
): Promise<string> {
  return invoke("devices_pair_id", { deviceId, address: address || null });
}

export function pairWithInvitation(
  invitation: string,
  address?: string,
): Promise<string> {
  return invoke("devices_pair_invitation", {
    invitation,
    address: address || null,
  });
}

export const createPairingInvitation = () =>
  invoke<[string, number]>("host_invitation_create");
export const revokePairingInvitation = () =>
  invoke<void>("host_invitation_revoke");

export function addInternetDevice(
  relayUrl: string,
  ticket: string,
  relayToken?: string,
): Promise<string> {
  return invoke("devices_add_internet", {
    config: { relayUrl, ticket, relayToken: relayToken || null },
  });
}

export interface TrustedView {
  deviceId: string;
  name: string;
  os: string;
  unattended?: boolean;
}

export interface DesktopScreen {
  label: string;
  port: number;
}

export const enableUnattended = (peer: string) =>
  invoke<void>("unattended_enable", { peer });
export const disableUnattended = (peer: string) =>
  invoke<void>("unattended_disable", { peer });
export const sharedScreens = (peer: string, address: string) =>
  invoke<DesktopScreen[]>("connection_screens", { peer, address });
export const quickConnect = (
  peer: string,
  address: string,
  port?: number,
  replace?: string,
  windowed?: boolean,
  control?: boolean,
) =>
  invoke<boolean>("connection_quick_connect", {
    ...(control === undefined ? {} : { control }),
    peer,
    address,
    port: port ?? null,
    replace: replace ?? null,
    windowed: windowed ?? null,
  });

export interface HostStatus {
  active: boolean;
  fingerprint: string;
  address: string | null;
  discoveryError: string | null;
  controllerId: string | null;
  controllerDiscoveryError: string | null;
  hostError?: string | null;
  internetTicket?: string | null;
  pending: {
    requestId: string;
    controllerId: string;
    controllerName: string;
    code: string;
    expiresAtMs: number;
  }[];
  trusted: TrustedView[];
}

export const fetchHostStatus = () => invoke<HostStatus>("host_status");
export const startHost = (
  address?: string,
  relayUrl?: string,
  relayToken?: string,
) =>
  invoke<void>("host_start", {
    address: address || null,
    relayUrl: relayUrl || null,
    relayToken: relayToken || null,
  });
export const stopHost = () => invoke<void>("host_stop");
export const respondToPairing = (
  requestId: string,
  approve: boolean,
  allowAccess = false,
) =>
  invoke<void>("host_pair_respond", {
    requestId,
    approve,
    ...(approve && allowAccess ? { allowAccess: true } : {}),
  });
export const revokeController = (deviceId: string) =>
  invoke<void>("host_revoke", { deviceId });

/** Begin the SAS pairing flow for a discovered device. */
export function devicePair(deviceId: string): Promise<void> {
  return invoke("device_pair", { deviceId });
}

/** Confirm a pairing challenge after the SAS codes match. */
export function deviceConfirm(deviceId: string): Promise<void> {
  return invoke("device_confirm", { deviceId });
}

/** Cancel an in-flight pairing attempt. */
export function deviceCancel(deviceId: string): Promise<void> {
  return invoke("device_cancel", { deviceId });
}

/** Retry a device whose connection failed. */
export function deviceRetry(deviceId: string): Promise<void> {
  return invoke("device_retry", { deviceId });
}

/** Disconnect a paired device (keeps its trust). */
export function deviceDisconnect(deviceId: string): Promise<void> {
  return invoke("device_disconnect", { deviceId });
}

/** Forget a device entirely, revoking its pinned identity. */
export function deviceForget(deviceId: string): Promise<void> {
  return invoke("device_forget", { deviceId });
}

/**
 * Subscribe to device lifecycle events. Returns an unsubscribe function;
 * safe to call from an effect cleanup.
 */
export function onDeviceStatus(
  handler: (event: DeviceEvent) => void,
): Promise<UnlistenFn> {
  return listen<DeviceEvent>("device-status", (e) => handler(e.payload));
}

/** Subscribe to backend resync hints (the event stream lagged behind). */
export function onDeviceResync(handler: () => void): Promise<UnlistenFn> {
  return listen("device-resync", () => handler());
}

export interface NativeReport {
  displays: number;
  fileChunkBytes: number;
  clipboardBytes: number;
}

export function fetchNativeReport() {
  return invoke<NativeReport>("native_report");
}
