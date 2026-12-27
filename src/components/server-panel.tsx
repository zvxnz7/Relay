import { lazy, Suspense, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Link } from "react-router-dom";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { errorMessage } from "@/lib/tauri";
const TerminalWorkspace = lazy(() =>
  import("@/components/terminal-workspace").then((m) => ({
    default: m.TerminalWorkspace,
  })),
);

const kinds = [
  "containers",
  "compose",
  "images",
  "volumes",
  "systemd",
  "windowsServices",
  "scheduledTasks",
  "shortcuts",
] as const;
type Kind = (typeof kinds)[number];
type Action = "start" | "stop" | "restart" | "enable" | "disable" | "remove";
type Item = { id: string; name: string; state: string; detail: string };
type Result =
  | {
      administration: {
        result:
          | { items: { items: Item[] } }
          | { text: { text: string } }
          | "completed";
      };
    }
  | { error: { message: string } };
type Point = { at: number; cpu: number; memory: number };
type Preferences = {
  name: string;
  group: string;
  cpuAlert: number;
  history: Point[];
};
const labels: Record<Kind, string> = {
  containers: "Containers",
  compose: "Compose projects",
  images: "Images",
  volumes: "Volumes",
  systemd: "Linux services",
  windowsServices: "Windows services",
  scheduledTasks: "Scheduled tasks and timers",
  shortcuts: "Command shortcuts",
};
const actions: Record<Kind, Action[]> = {
  containers: ["start", "stop", "restart", "remove"],
  compose: ["start", "stop", "restart", "remove"],
  images: ["remove"],
  volumes: ["remove"],
  systemd: ["start", "stop", "restart", "enable", "disable"],
  windowsServices: ["start", "stop", "restart", "enable", "disable"],
  scheduledTasks: ["start", "stop", "restart", "enable", "disable"],
  shortcuts: [],
};
function load(peer: string): Preferences {
  try {
    const raw = JSON.parse(
      localStorage.getItem("relay.server." + peer) ?? "{}",
    ) as Partial<Preferences>;
    return {
      name: typeof raw.name === "string" ? raw.name : peer,
      group: typeof raw.group === "string" ? raw.group : "",
      cpuAlert:
        typeof raw.cpuAlert === "number" &&
        raw.cpuAlert >= 1 &&
        raw.cpuAlert <= 100
          ? raw.cpuAlert
          : 0,
      history: Array.isArray(raw.history)
        ? raw.history
            .filter(
              (p) =>
                Number.isFinite(p.at) &&
                Number.isFinite(p.cpu) &&
                Number.isFinite(p.memory),
            )
            .slice(-120)
        : [],
    };
  } catch {
    return { name: peer, group: "", cpuAlert: 0, history: [] };
  }
}
function groups(): [string, string[]][] {
  const result = new Map<string, string[]>();
  try {
    for (let i = 0; i < localStorage.length; i++) {
      const key = localStorage.key(i);
      if (!key?.startsWith("relay.server.")) continue;
      const item = load(key.slice("relay.server.".length));
      if (!item.group.trim()) continue;
      const group = item.group.trim();
      result.set(group, [...(result.get(group) ?? []), item.name]);
    }
  } catch {
    return [];
  }
  return [...result.entries()].sort(([a], [b]) => a.localeCompare(b));
}
function HistoryChart({ points }: { points: Point[] }) {
  const line = (key: "cpu" | "memory") =>
    points
      .map(
        (p, i) =>
          (points.length < 2 ? 0 : (i * 100) / (points.length - 1)) +
          "," +
          (100 - Math.max(0, Math.min(100, p[key]))),
      )
      .join(" ");
  return (
    <svg
      role="img"
      aria-label="CPU and memory usage history"
      viewBox="0 0 100 100"
      preserveAspectRatio="none"
      className="h-20 w-full"
    >
      <polyline
        points={line("cpu")}
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        className="text-primary"
        vectorEffect="non-scaling-stroke"
      />
      <polyline
        points={line("memory")}
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        className="text-muted-foreground"
        vectorEffect="non-scaling-stroke"
      />
    </svg>
  );
}
export function ServerPanel({
  peer,
  endpoint,
  deviceName,
}: {
  peer: string;
  endpoint: string;
  deviceName: string;
}) {
  const [kind, setKind] = useState<Kind>("containers");
  const [items, setItems] = useState<Item[]>([]);
  const [output, setOutput] = useState("");
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const [pending, setPending] = useState<{
    item: Item;
    action: Action | "run";
  }>();
  const [container, setContainer] = useState("");
  const [prefs, setPrefs] = useState(() => ({
    ...load(peer),
    name: deviceName,
  }));
  const [watch, setWatch] = useState(false);
  const [monitorError, setMonitorError] = useState("");
  const [sample, setSample] = useState<Point>();
  function save(next: Preferences) {
    setPrefs(next);
    try {
      localStorage.setItem("relay.server." + peer, JSON.stringify(next));
    } catch (e) {
      setMessage(errorMessage(e));
    }
  }
  useEffect(() => {
    if (!watch || !endpoint) return;
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function poll() {
      try {
        const response = await invoke<{
          monitor?: {
            sample: {
              metrics: {
                cpuPercent: number;
                memoryUsed: number;
                memoryTotal: number;
              };
            };
          };
          error?: { message: string };
        }>("management_request", { peer, endpoint, request: "monitor" });
        if (response.error) throw new Error(response.error.message);
        if (!response.monitor) throw new Error("Unexpected monitor response");
        const m = response.monitor.sample.metrics;
        const point = {
          at: Date.now(),
          cpu: m.cpuPercent,
          memory: m.memoryTotal ? (100 * m.memoryUsed) / m.memoryTotal : 0,
        };
        if (active) {
          setSample(point);
          setMonitorError("");
          setPrefs((old) => {
            const next = {
              ...old,
              history: [...old.history, point].slice(-120),
            };
            try {
              localStorage.setItem(
                "relay.server." + peer,
                JSON.stringify(next),
              );
            } catch (e) {
              setMonitorError(errorMessage(e));
            }
            return next;
          });
        }
      } catch (e) {
        if (active) setMonitorError(errorMessage(e));
      }
      if (active) timer = setTimeout(() => void poll(), 30000);
    }
    void poll();
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [watch, peer, endpoint]);
  async function send(request: unknown) {
    setBusy(true);
    setMessage("");
    setOutput("");
    try {
      const response = await invoke<Result>("management_request", {
        peer,
        endpoint,
        request: { administration: { request } },
      });
      if ("error" in response) throw new Error(response.error.message);
      const result = response.administration.result;
      if (result === "completed") setMessage("Operation completed");
      else if ("items" in result) setItems(result.items.items);
      else setOutput(result.text.text);
    } catch (e) {
      setMessage(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <>
      <Card>
        <CardHeader>
          <CardTitle>Server dashboard</CardTitle>
          <CardDescription>
            Preferences and history are stored on this controller. Monitoring
            runs while this page is open.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          <Input
            aria-label="Device group"
            placeholder="Device group, e.g. Home servers"
            value={prefs.group}
            onChange={(e) =>
              save({ ...prefs, group: e.target.value.slice(0, 80) })
            }
          />
          <label className="flex items-center gap-2 text-sm">
            CPU alert threshold (%)
            <Input
              className="w-24"
              type="number"
              min={0}
              max={100}
              value={prefs.cpuAlert}
              onChange={(e) =>
                save({
                  ...prefs,
                  cpuAlert: Math.max(
                    0,
                    Math.min(100, Number(e.target.value) || 0),
                  ),
                })
              }
            />
          </label>
          <Button variant="outline" onClick={() => setWatch(!watch)}>
            {watch ? "Stop monitoring" : "Monitor this device"}
          </Button>
          {monitorError && <p role="alert">{monitorError}</p>}
          {sample && (
            <p role="status">
              CPU {sample.cpu.toFixed(1)}% · Memory {sample.memory.toFixed(1)}%
              {prefs.cpuAlert > 0 && sample.cpu >= prefs.cpuAlert
                ? " · CPU alert"
                : ""}
            </p>
          )}
          {prefs.history.length > 0 && (
            <div className="space-y-2">
              <HistoryChart points={prefs.history} />
              <p className="text-sm text-muted-foreground">
                CPU · Memory (muted) · {prefs.history.length} saved samples ·
                Last {new Date(prefs.history.at(-1)!.at).toLocaleString()}
              </p>
            </div>
          )}
          {groups().map(([group, devices]) => (
            <p key={group} className="text-sm text-muted-foreground">
              {group} · {devices.sort().join(", ")}
            </p>
          ))}
          <Link className="text-sm underline" to="/files">
            Manage shared libraries
          </Link>
        </CardContent>
      </Card>
      <Card>
        <CardHeader>
          <CardTitle>Server administration</CardTitle>
          <CardDescription>
            Operations use the host account's existing permissions. The host
            must grant read or control access.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          <select
            aria-label="Resource type"
            className="rounded-md border bg-background p-2"
            value={kind}
            onChange={(e) => {
              setKind(e.target.value as Kind);
              setItems([]);
              setOutput("");
              setPending(undefined);
              setContainer("");
            }}
          >
            {kinds.map((k) => (
              <option key={k} value={k}>
                {labels[k]}
              </option>
            ))}
          </select>
          <Button
            disabled={busy || !endpoint}
            onClick={() => void send({ list: { kind } })}
          >
            List
          </Button>
          {message && <p role="status">{message}</p>}
          {items.map((item) => (
            <div key={item.id} className="space-y-2 rounded-md border p-3">
              <p className="font-medium">{item.name || item.id}</p>
              <p className="break-all text-xs text-muted-foreground">
                {item.state} · {item.detail}
              </p>
              <div className="flex flex-wrap gap-2">
                {(kind === "containers" || kind === "systemd") && (
                  <Button
                    variant="outline"
                    disabled={busy}
                    onClick={() => void send({ logs: { kind, id: item.id } })}
                  >
                    Logs
                  </Button>
                )}
                {kind === "containers" && (
                  <Button
                    variant="outline"
                    onClick={() => setContainer(item.id)}
                  >
                    Terminal
                  </Button>
                )}
                {kind === "shortcuts" && (
                  <Button
                    variant="outline"
                    onClick={() => setPending({ item, action: "run" })}
                  >
                    Run
                  </Button>
                )}
                {actions[kind].map((action) => (
                  <Button
                    key={action}
                    variant="outline"
                    disabled={busy}
                    onClick={() => setPending({ item, action })}
                  >
                    {action}
                  </Button>
                ))}
              </div>
            </div>
          ))}
          {pending && (
            <div role="alert" className="flex flex-wrap items-center gap-2">
              Confirm {pending.action} for{" "}
              {pending.item.name || pending.item.id}?
              <Button
                disabled={busy}
                onClick={() => {
                  const p = pending;
                  setPending(undefined);
                  void send(
                    p.action === "run"
                      ? { runShortcut: { id: p.item.id, confirmed: true } }
                      : {
                          act: {
                            kind,
                            id: p.item.id,
                            action: p.action,
                            confirmed: true,
                          },
                        },
                  );
                }}
              >
                Confirm
              </Button>
              <Button variant="outline" onClick={() => setPending(undefined)}>
                Cancel
              </Button>
            </div>
          )}
          {output && (
            <pre className="max-h-80 overflow-auto whitespace-pre-wrap break-all rounded-md bg-muted p-3 text-xs">
              {output}
            </pre>
          )}
          {container && (
            <div className="space-y-2">
              <Button variant="outline" onClick={() => setContainer("")}>
                Close container terminal
              </Button>
              <Suspense fallback={<p>Loading container terminal…</p>}>
                <TerminalWorkspace
                  key={container}
                  peer={peer}
                  endpoint={endpoint}
                  container={container}
                />
              </Suspense>
            </div>
          )}
        </CardContent>
      </Card>
    </>
  );
}
