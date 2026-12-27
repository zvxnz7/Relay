/** Local, non-sensitive administration preferences and bounded metric history. */
export interface AdminDevice {
  peer: string;
  name?: string;
  group: string;
  monitor: boolean;
  cpuLimit: number;
  memoryLimit: number;
}

export interface CommandShortcut {
  id: string;
  label: string;
  command: string;
}

export interface AdminSample {
  time: number;
  cpu: number;
  memory: number;
  disk: number | null;
}

export interface AdminAlert {
  peer: string;
  time: number;
  message: string;
}

export interface AdminWorkspace {
  version: 1;
  groups: string[];
  devices: AdminDevice[];
  shortcuts: CommandShortcut[];
  history: Record<string, AdminSample[]>;
  alerts: AdminAlert[];
}

export const EMPTY_WORKSPACE: AdminWorkspace = {
  version: 1,
  groups: [],
  devices: [],
  shortcuts: [],
  history: {},
  alerts: [],
};
export const WORKSPACE_KEY = "relay.admin-workspace.v1";
const PEER = /^[a-f0-9]{64}$/i;

export function validShortcut(label: string, command: string): boolean {
  return (
    label.trim().length > 0 &&
    label.trim().length <= 64 &&
    command.trim().length > 0 &&
    command.length <= 1024 &&
    Array.from(command).every((character) => {
      const code = character.charCodeAt(0);
      return code >= 32 && code !== 127;
    })
  );
}

export function limit(value: number): number {
  return Number.isFinite(value)
    ? Math.max(1, Math.min(100, Math.round(value)))
    : 90;
}

export function addSample(
  workspace: AdminWorkspace,
  peer: string,
  sample: AdminSample,
): AdminWorkspace {
  const device = workspace.devices.find((entry) => entry.peer === peer);
  if (!device?.monitor || !PEER.test(peer)) return workspace;
  const previous = workspace.history[peer]?.at(-1);
  const alerts: AdminAlert[] = [];
  for (const [label, value, threshold, old] of [
    ["CPU", sample.cpu, device.cpuLimit, previous?.cpu],
    ["Memory", sample.memory, device.memoryLimit, previous?.memory],
  ] as const) {
    if (value >= threshold && (old === undefined || old < threshold)) {
      alerts.push({
        peer,
        time: sample.time,
        message: label + " reached " + Math.round(value) + "%",
      });
    }
  }
  return {
    ...workspace,
    history: {
      ...workspace.history,
      [peer]: [...(workspace.history[peer] ?? []), sample].slice(-120),
    },
    alerts: [...workspace.alerts, ...alerts].slice(-100),
  };
}

/** Reject malformed or oversized local data and keep the application usable. */
export function parseWorkspace(raw: string | null): AdminWorkspace {
  if (!raw) return EMPTY_WORKSPACE;
  if (raw.length > 1_000_000)
    throw new Error("Administration data is too large");
  const value: unknown = JSON.parse(raw);
  if (
    !value ||
    typeof value !== "object" ||
    !("version" in value) ||
    value.version !== 1
  )
    throw new Error("Unsupported administration data version");
  const data = value as Partial<AdminWorkspace>;
  if (
    !Array.isArray(data.groups) ||
    data.groups.length > 32 ||
    !data.groups.every(
      (g) => typeof g === "string" && g.length > 0 && g.length <= 64,
    ) ||
    !Array.isArray(data.devices) ||
    data.devices.length > 32 ||
    !data.devices.every(
      (d) =>
        d &&
        PEER.test(d.peer) &&
        (d.name === undefined ||
          (typeof d.name === "string" && d.name.length <= 256)) &&
        typeof d.group === "string" &&
        (d.group === "" || data.groups!.includes(d.group)) &&
        typeof d.monitor === "boolean" &&
        Number.isFinite(d.cpuLimit) &&
        Number.isFinite(d.memoryLimit),
    ) ||
    !Array.isArray(data.shortcuts) ||
    data.shortcuts.length > 32 ||
    !data.shortcuts.every(
      (s) =>
        s &&
        typeof s.id === "string" &&
        typeof s.label === "string" &&
        typeof s.command === "string" &&
        validShortcut(s.label, s.command),
    ) ||
    !data.history ||
    typeof data.history !== "object" ||
    !Array.isArray(data.alerts) ||
    data.alerts.length > 100
  )
    throw new Error("Invalid administration data");
  const history: Record<string, AdminSample[]> = {};
  for (const [peer, samples] of Object.entries(data.history)) {
    if (
      !PEER.test(peer) ||
      !Array.isArray(samples) ||
      samples.length > 120 ||
      !samples.every(
        (s) =>
          s &&
          Number.isFinite(s.time) &&
          Number.isFinite(s.cpu) &&
          Number.isFinite(s.memory) &&
          (s.disk === null || Number.isFinite(s.disk)),
      )
    )
      throw new Error("Invalid administration history");
    if (data.devices.some((device) => device.peer === peer))
      history[peer] = samples;
  }
  if (
    !data.alerts.every(
      (a) =>
        a &&
        PEER.test(a.peer) &&
        Number.isFinite(a.time) &&
        typeof a.message === "string" &&
        a.message.length <= 128,
    )
  )
    throw new Error("Invalid administration alerts");
  return {
    version: 1,
    groups: data.groups,
    devices: data.devices.map((d) => ({
      ...d,
      cpuLimit: limit(d.cpuLimit),
      memoryLimit: limit(d.memoryLimit),
    })),
    shortcuts: data.shortcuts,
    history,
    alerts: data.alerts,
  };
}
