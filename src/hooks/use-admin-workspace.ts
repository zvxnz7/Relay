import { useEffect } from "react";
import { create } from "zustand";
import { invoke } from "@tauri-apps/api/core";
import {
  addSample,
  EMPTY_WORKSPACE,
  parseWorkspace,
  WORKSPACE_KEY,
  type AdminSample,
  type AdminWorkspace,
} from "@/lib/admin-workspace";
import { errorMessage, fetchDevices } from "@/lib/tauri";

type MonitorState = { kind: "ready" } | { kind: "error"; message: string };
interface AdminStore {
  workspace: AdminWorkspace;
  storageError: string;
  status: Record<string, MonitorState>;
  change: (edit: (current: AdminWorkspace) => AdminWorkspace) => void;
  sample: (peer: string, sample: AdminSample) => void;
  setStatus: (peer: string, status: MonitorState) => void;
  reset: () => void;
}

function initial() {
  try {
    return {
      workspace: parseWorkspace(localStorage.getItem(WORKSPACE_KEY)),
      storageError: "",
    };
  } catch (error) {
    return { workspace: EMPTY_WORKSPACE, storageError: errorMessage(error) };
  }
}

export const useAdminStore = create<AdminStore>((set, get) => ({
  ...initial(),
  status: {},
  change(edit) {
    const current = get();
    const workspace = edit(current.workspace);
    if (workspace === current.workspace) return;
    if (current.storageError) {
      set({ storageError: current.storageError });
      return;
    }
    try {
      localStorage.setItem(WORKSPACE_KEY, JSON.stringify(workspace));
      set({ workspace, storageError: "" });
    } catch (error) {
      set({ storageError: errorMessage(error) });
    }
  },
  sample(peer, sample) {
    get().change((workspace) => addSample(workspace, peer, sample));
  },
  setStatus(peer, status) {
    if (get().status[peer]?.kind === "ready" && status.kind === "error") {
      get().change((workspace) => ({
        ...workspace,
        alerts: [
          ...workspace.alerts,
          { peer, time: Date.now(), message: "Monitoring unavailable" },
        ].slice(-100),
      }));
    }
    set((state) => ({ status: { ...state.status, [peer]: status } }));
  },
  reset() {
    try {
      localStorage.setItem(WORKSPACE_KEY, JSON.stringify(EMPTY_WORKSPACE));
      set({ workspace: EMPTY_WORKSPACE, storageError: "", status: {} });
    } catch (error) {
      set({ storageError: errorMessage(error) });
    }
  },
}));

interface MonitorResponse {
  monitor?: {
    sample: {
      metrics: {
        cpuPercent: number;
        memoryTotal: number;
        memoryUsed: number;
        disks: { total: number; available: number }[];
      };
    };
  };
  error?: { message: string };
}

/** Poll only devices explicitly enabled in the local workspace. */
export function AdminSampler() {
  const devices = useAdminStore((state) => state.workspace.devices);
  const sample = useAdminStore((state) => state.sample);
  const setStatus = useAdminStore((state) => state.setStatus);
  const storageError = useAdminStore((state) => state.storageError);
  useEffect(() => {
    const enabled = devices.filter((device) => device.monitor);
    if (!enabled.length || storageError) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      try {
        const known = await fetchDevices();
        let index = 0;
        async function worker() {
          while (active) {
            const item = enabled[index++];
            if (!item) return;
            const device = known.find(
              (entry) => entry.deviceId === item.peer && entry.trusted,
            );
            try {
              if (!device?.endpoint)
                throw new Error("Paired host is unavailable");
              const response = await invoke<MonitorResponse>(
                "management_request",
                {
                  peer: item.peer,
                  endpoint: device.endpoint,
                  request: "monitor",
                },
              );
              if (response.error) throw new Error(response.error.message);
              const metrics = response.monitor?.sample.metrics;
              if (
                !metrics ||
                !Number.isFinite(metrics.cpuPercent) ||
                metrics.memoryTotal <= 0 ||
                !Number.isFinite(metrics.memoryUsed)
              )
                throw new Error("Invalid metrics response");
              const disks = metrics.disks.filter((disk) => disk.total > 0);
              const disk = disks.length
                ? Math.max(
                    ...disks.map((d) => (1 - d.available / d.total) * 100),
                  )
                : null;
              if (active) {
                sample(item.peer, {
                  time: Date.now(),
                  cpu: Math.max(0, Math.min(100, metrics.cpuPercent)),
                  memory: Math.max(
                    0,
                    Math.min(
                      100,
                      (metrics.memoryUsed / metrics.memoryTotal) * 100,
                    ),
                  ),
                  disk: disk === null ? null : Math.max(0, Math.min(100, disk)),
                });
                setStatus(item.peer, { kind: "ready" });
              }
            } catch (error) {
              if (active)
                setStatus(item.peer, {
                  kind: "error",
                  message: errorMessage(error),
                });
            }
          }
        }
        await Promise.all([worker(), worker()]);
      } catch (error) {
        if (active)
          for (const device of enabled)
            setStatus(device.peer, {
              kind: "error",
              message: errorMessage(error),
            });
      } finally {
        if (active) timer = setTimeout(() => void poll(), 30_000);
      }
    }
    void poll();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [devices, sample, setStatus, storageError]);
  return null;
}
