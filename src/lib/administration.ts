export type AdminEngine = "docker" | "systemd" | "windows";
export type AdminAction =
  "start" | "stop" | "restart" | "enable" | "disable" | "up" | "down";
export type AdminMode =
  | "containers"
  | "dockerAssets"
  | "composeProjects"
  | "systemd"
  | "windows"
  | "shortcuts"
  | "scheduledTasks";

export interface Container {
  id: string;
  name: string;
  image: string;
  state: string;
  status: string;
  project: string | null;
  cpuPercent: number | null;
  memoryPercent: number | null;
}
interface Asset {
  name: string;
  detail: string;
}
interface Service {
  name: string;
  label: string;
  state: string;
  startup: string | null;
}
interface Task {
  name: string;
  state: string;
}
export type AdminResult =
  | {
      containers: {
        containers: Container[];
        truncated: boolean;
        usageError?: string | null;
      };
    }
  | { assets: { images: Asset[]; volumes: Asset[]; truncated: boolean } }
  | { projects: { projects: Asset[]; truncated: boolean } }
  | { services: { services: Service[]; truncated: boolean } }
  | { tasks: { tasks: Task[]; truncated: boolean } }
  | { shortcuts: { names: string[] } }
  | { text: { output: string } }
  | "completed";

export type AdminRequest =
  | "containers"
  | "dockerAssets"
  | "composeProjects"
  | "scheduledTasks"
  | "shortcuts"
  | { services: { engine: AdminEngine } }
  | { logs: { engine: AdminEngine; name: string } }
  | {
      control: {
        engine: AdminEngine;
        name: string;
        action: AdminAction;
        confirmed: boolean;
      };
    }
  | {
      composeControl: {
        project: string;
        action: AdminAction;
        confirmed: boolean;
      };
    }
  | { runTask: { name: string; confirmed: boolean } }
  | { runShortcut: { name: string; confirmed: boolean } };

export function listing(mode: AdminMode): AdminRequest {
  if (mode === "systemd" || mode === "windows")
    return { services: { engine: mode } };
  return mode;
}
