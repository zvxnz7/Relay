import { relayId, validRelayId } from "@/lib/device-id";
import type { DeviceView } from "@/lib/tauri";

export function resolveTarget(
  value: string,
  devices: DeviceView[],
  local?: string,
) {
  const raw = value.trim();
  const hint = raw.replace(/[-\s]/g, "").toLowerCase();
  if (validRelayId(raw)) {
    const matches = (id: string) =>
      id.toLowerCase() === hint ||
      (hint.length === 12 && id.toLowerCase().startsWith(hint)) ||
      relayId(id).replaceAll(" ", "") === hint;
    if (local && matches(local))
      return { error: "That is your own Relay ID." } as const;
    const found = devices.filter((device) => matches(device.deviceId));
    if (found.length > 1)
      return {
        error: "More than one computer matches. Choose a tile.",
      } as const;
    return found[0] ? ({ device: found[0] } as const) : ({ id: raw } as const);
  }
  // Rust validates the normalized socket address and rejects unreachable forms.
  const address =
    /^([0-9]{1,3}\.){3}[0-9]{1,3}$/.test(raw) || /^\[[0-9a-f:]+\]$/i.test(raw)
      ? raw + ":51820"
      : raw;
  if (!/^(?:[0-9.]+|\[[a-f0-9:]+\]):[0-9]{1,5}$/i.test(address))
    return { error: "Enter a Relay ID or IP address." } as const;
  const known = devices.filter(
    (device) => !device.internet && device.endpoint === address,
  );
  if (known.length > 1)
    return { error: "More than one computer matches. Choose a tile." } as const;
  return known[0] ? ({ device: known[0] } as const) : ({ address } as const);
}
