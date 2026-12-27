import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { PageHeader } from "@/components/layout/page-header";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { useDevices } from "@/hooks/use-devices";
import { errorMessage } from "@/lib/tauri";
import {
  ManagementPanel,
  HostPermissions,
} from "@/components/management-panel";

interface Metrics {
  cpuPercent: number;
  memoryTotal: number;
  memoryUsed: number;
  swapTotal: number;
  swapUsed: number;
  uptimeSeconds: number;
  disks: { name: string; mount: string; total: number; available: number }[];
  networks: {
    name: string;
    receivedPerSecond: number;
    sentPerSecond: number;
  }[];
  temperatures: { name: string; celsius: number }[];
}
type Response =
  { metrics: { sample: Metrics } } | { error: { message: string } };

function bytes(n: number) {
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(1)} GiB`;
  if (n >= 1024 ** 2) return `${(n / 1024 ** 2).toFixed(1)} MiB`;
  return `${(n / 1024).toFixed(1)} KiB`;
}
function percent(used: number, total: number) {
  return total ? Math.max(0, Math.min(100, (used / total) * 100)) : 0;
}
function Meter({ value }: { value: number }) {
  return (
    <div
      role="meter"
      aria-valuenow={Math.round(value)}
      aria-valuemin={0}
      aria-valuemax={100}
      className="h-2 overflow-hidden rounded-full bg-muted"
    >
      <div
        className="h-full rounded-full bg-primary transition-[width]"
        style={{ width: `${value}%` }}
      />
    </div>
  );
}
function MetricsPanel({
  peer,
  endpoint,
}: {
  peer?: string;
  endpoint?: string;
}) {
  const [sample, setSample] = useState<Metrics>();
  const [failure, setFailure] = useState("");
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function refresh() {
      try {
        let next: Metrics;
        if (!peer) next = await invoke<Metrics>("local_metrics");
        else {
          if (!endpoint?.trim())
            throw new Error("Enter the host's pairing address");
          const response = await invoke<Response>("management_request", {
            peer,
            endpoint: endpoint.trim(),
            request: "metrics",
          });
          if ("error" in response) throw new Error(response.error.message);
          if (!("metrics" in response))
            throw new Error("Unexpected metrics response");
          next = response.metrics.sample;
        }
        if (active) {
          setSample(next);
          setFailure("");
          timer = setTimeout(() => void refresh(), 3000);
        }
      } catch (e) {
        if (active) {
          setSample(undefined);
          setFailure(errorMessage(e));
        }
      }
    }
    timer = setTimeout(
      () => {
        setSample(undefined);
        setFailure("");
        void refresh();
      },
      peer ? 600 : 0,
    );
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [peer, endpoint, retry]);
  return (
    <Card>
      <CardHeader>
        <CardTitle>{peer ? "Remote metrics" : "This computer"}</CardTitle>
      </CardHeader>
      <CardContent className="space-y-3">
        {failure && (
          <div className="space-y-2">
            <p role="alert" className="text-sm text-destructive">
              {failure}
            </p>
            <button
              className="text-sm underline"
              onClick={() => setRetry((n) => n + 1)}
            >
              Retry sampling
            </button>
          </div>
        )}
        {!sample && !failure && (
          <p className="text-sm text-muted-foreground">
            Sampling system metrics…
          </p>
        )}
        {sample && (
          <div className="grid gap-4 md:grid-cols-2 xl:grid-cols-3">
            <div className="space-y-2 rounded-lg border p-3">
              <p className="text-sm font-medium">
                CPU · {sample.cpuPercent.toFixed(1)}%
              </p>
              <Meter value={sample.cpuPercent} />
            </div>
            <div className="space-y-2 rounded-lg border p-3">
              <p className="text-sm font-medium">
                Memory · {bytes(sample.memoryUsed)} /{" "}
                {bytes(sample.memoryTotal)}
              </p>
              <Meter value={percent(sample.memoryUsed, sample.memoryTotal)} />
            </div>
            <div className="space-y-2 rounded-lg border p-3">
              <p className="text-sm font-medium">
                Swap · {bytes(sample.swapUsed)} / {bytes(sample.swapTotal)}
              </p>
              <Meter value={percent(sample.swapUsed, sample.swapTotal)} />
            </div>
            {sample.disks.map((d) => (
              <div key={d.mount} className="space-y-2 rounded-lg border p-3">
                <p className="break-all text-sm font-medium">
                  Disk · {d.mount}
                </p>
                <p className="text-xs text-muted-foreground">
                  {bytes(d.available)} free of {bytes(d.total)}
                </p>
                <Meter value={percent(d.total - d.available, d.total)} />
              </div>
            ))}
            {sample.networks.map((n) => (
              <div key={n.name} className="rounded-lg border p-3">
                <p className="text-sm font-medium">Network · {n.name}</p>
                <p className="text-xs text-muted-foreground">
                  Receive {bytes(n.receivedPerSecond)}/s · Send{" "}
                  {bytes(n.sentPerSecond)}/s
                </p>
              </div>
            ))}
            {sample.temperatures.map((t) => (
              <div key={t.name} className="rounded-lg border p-3">
                <p className="text-sm font-medium">
                  {t.name} · {t.celsius.toFixed(1)} °C
                </p>
              </div>
            ))}
            {!sample.temperatures.length && (
              <p className="text-xs text-muted-foreground">
                Temperature sensors are unavailable on this system.
              </p>
            )}
            <p className="text-xs text-muted-foreground">
              Uptime · {Math.floor(sample.uptimeSeconds / 3600)} h
            </p>
          </div>
        )}
      </CardContent>
    </Card>
  );
}

export function SystemMonitorPage() {
  const devices = useDevices();
  const paired =
    devices.status === "ready" ? devices.data.filter((d) => d.trusted) : [];
  const [selected, setSelected] = useState("");
  const [endpoint, setEndpoint] = useState("");
  const peer = paired.find((d) => d.deviceId === selected);
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="System Monitor"
        description="Live system metrics and authorized device management."
      />
      <div className="space-y-4 p-6">
        <MetricsPanel />
        <Card>
          <CardHeader>
            <CardTitle>Remote host</CardTitle>
            <CardDescription>
              Choose a paired host. Its local account must grant each operation.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            <select
              aria-label="Monitor device"
              className="w-full rounded-md border bg-background p-2 text-sm"
              value={selected}
              onChange={(e) => {
                const id = e.target.value;
                setSelected(id);
                setEndpoint(
                  paired.find((d) => d.deviceId === id)?.endpoint ?? "",
                );
              }}
            >
              <option value="">Select a host</option>
              {paired.map((d) => (
                <option key={d.deviceId} value={d.deviceId}>
                  {d.name}
                </option>
              ))}
            </select>
            {selected && (
              <input
                aria-label="Host pairing address"
                className="w-full rounded-md border bg-background p-2 text-sm"
                value={endpoint}
                onChange={(e) => setEndpoint(e.target.value)}
                placeholder="192.168.1.20:51820"
              />
            )}
            {devices.status === "error" && (
              <p role="alert" className="text-sm text-destructive">
                {devices.message}
              </p>
            )}
          </CardContent>
        </Card>
        {peer && (
          <MetricsPanel
            key={`${peer.deviceId}:${endpoint}`}
            peer={peer.deviceId}
            endpoint={endpoint}
          />
        )}
        <ManagementPanel
          key={`${peer?.deviceId ?? ""}:${endpoint}`}
          peer={peer?.deviceId}
          endpoint={endpoint}
        />
        <HostPermissions />
      </div>
    </div>
  );
}
