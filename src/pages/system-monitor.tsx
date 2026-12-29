import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Localized } from "@/components/localized";
import { useLocale } from "@/hooks/use-locale";
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useSearchParams } from "react-router-dom";
import { PageHeader } from "@/components/layout/page-header";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { useDevices } from "@/hooks/use-devices";
import { errorMessage } from "@/lib/tauri";
import { ProcessPanel } from "@/components/process-panel";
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
interface MonitorSnapshot {
  metrics: Metrics;
  cpuModel: string | null;
  cpuFrequencyMhz: number | null;
  logicalCores: number;
  physicalCores: number | null;
  operatingSystem: string | null;
  disks: {
    mount: string;
    readPerSecond: number | null;
    writePerSecond: number | null;
  }[];
  gpus: {
    name: string;
    utilizationPercent: number | null;
    temperatureCelsius: number | null;
    memoryUsed: number | null;
    memoryTotal: number | null;
    powerWatts: number | null;
  }[];
  batteries: { name: string; percent: number; charging: boolean | null }[];
}
type Response =
  { monitor: { sample: MonitorSnapshot } } | { error: { message: string } };

function bytes(n: number) {
  if (n >= 1024 ** 3) return `${(n / 1024 ** 3).toFixed(1)} GiB`;
  if (n >= 1024 ** 2) return `${(n / 1024 ** 2).toFixed(1)} MiB`;
  return `${(n / 1024).toFixed(1)} KiB`;
}
function percent(used: number, total: number) {
  return total ? Math.max(0, Math.min(100, (used / total) * 100)) : 0;
}
function Meter({ value, label }: { value: number; label: string }) {
  return (
    <div
      role="meter"
      aria-label={label}
      aria-valuenow={Math.round(value)}
      aria-valuemin={0}
      aria-valuemax={100}
      className="h-1 overflow-hidden rounded-full bg-muted"
    >
      <div
        className="h-full rounded-full bg-primary transition-[width]"
        style={{ width: `${value}%` }}
      />
    </div>
  );
}
function Chart({ values, label }: { values: number[]; label: string }) {
  const { t } = useLocale();
  const points = values
    .map(
      (value, i) =>
        `${values.length < 2 ? 0 : (i / (values.length - 1)) * 100},${100 - Math.max(0, Math.min(100, value))}`,
    )
    .join(" ");
  return (
    <svg
      role="img"
      aria-label={t(label)}
      viewBox="0 0 100 100"
      preserveAspectRatio="none"
      className="h-16 w-full text-primary"
    >
      <path
        d="M0 50 H100"
        stroke="currentColor"
        strokeOpacity=".2"
        strokeWidth="1"
        vectorEffect="non-scaling-stroke"
      />
      <polyline
        points={points}
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        vectorEffect="non-scaling-stroke"
      />
    </svg>
  );
}
function MetricsPanel({
  peer,
  endpoint,
}: {
  peer?: string;
  endpoint?: string;
}) {
  const { t } = useLocale();
  const [snapshot, setSnapshot] = useState<MonitorSnapshot>();
  const [history, setHistory] = useState<{ cpu: number; memory: number }[]>([]);
  const [interval, setIntervalSeconds] = useState(3);
  const sample = snapshot?.metrics;
  const [failure, setFailure] = useState("");
  const [retry, setRetry] = useState(0);
  useEffect(() => {
    let active = true;
    let timer: ReturnType<typeof setTimeout>;
    async function refresh() {
      try {
        let next: MonitorSnapshot;
        if (!peer) next = await invoke<MonitorSnapshot>("local_monitor");
        else {
          if (!endpoint?.trim())
            throw new Error("Enter the host's pairing address");
          const response = await invoke<Response>("management_request", {
            peer,
            endpoint: endpoint.trim(),
            request: "monitor",
          });
          if ("error" in response) throw new Error(response.error.message);
          if (!("monitor" in response))
            throw new Error("Unexpected metrics response");
          next = response.monitor.sample;
        }
        if (active) {
          setSnapshot(next);
          setHistory((old) =>
            [
              ...old,
              {
                cpu: next.metrics.cpuPercent,
                memory: percent(
                  next.metrics.memoryUsed,
                  next.metrics.memoryTotal,
                ),
              },
            ].slice(-60),
          );
          setFailure("");
          timer = setTimeout(() => void refresh(), interval * 1000);
        }
      } catch (e) {
        if (active) {
          setSnapshot(undefined);
          setFailure(errorMessage(e));
        }
      }
    }
    timer = setTimeout(
      () => {
        setSnapshot(undefined);
        setHistory([]);
        setFailure("");
        void refresh();
      },
      peer ? 600 : 0,
    );
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [peer, endpoint, retry, interval]);
  return (
    <Card>
      <CardHeader className="flex flex-wrap items-center justify-between gap-2">
        <CardTitle>{t(peer ? "Remote metrics" : "This computer")}</CardTitle>
        <label className="flex items-center gap-2 text-xs text-muted-foreground">
          <Localized text={"Sample interval"} />
          <select
            aria-label={t("Sample interval")}
            className="rounded-md border bg-background p-1"
            value={interval}
            onChange={(e) => setIntervalSeconds(Number(e.target.value))}
          >
            {[2, 3, 5, 10, 30].map((n) => (
              <option key={n} value={n}>
                {n}s
              </option>
            ))}
          </select>
        </label>
      </CardHeader>
      <CardContent className="space-y-3">
        {failure && (
          <div className="space-y-2">
            <p role="alert" className="text-sm text-destructive">
              {failure}
            </p>
            <Button
              variant="outline"
              size="sm"
              onClick={() => setRetry((n) => n + 1)}
            >
              <Localized text={"Retry sampling"} />
            </Button>
          </div>
        )}
        {!sample && !failure && (
          <p className="text-sm text-muted-foreground">
            <Localized text={"Sampling system metrics…"} />
          </p>
        )}
        {sample && (
          <div className="grid gap-3 tabular-nums md:grid-cols-2">
            <div className="space-y-2 rounded-lg border p-3">
              <p className="text-sm font-medium">
                CPU · {sample.cpuPercent.toFixed(1)}%
              </p>
              <Meter label={"CPU"} value={sample.cpuPercent} />
              <Chart
                label="Recent CPU utilization"
                values={history.map((h) => h.cpu)}
              />
              {snapshot?.cpuFrequencyMhz && (
                <p className="text-xs text-muted-foreground">
                  {snapshot.cpuFrequencyMhz} {t("MHz average")}
                </p>
              )}
            </div>
            <div className="space-y-2 rounded-lg border p-3">
              <p className="text-sm font-medium">
                {t("Memory")} · {bytes(sample.memoryUsed)} /{" "}
                {bytes(sample.memoryTotal)}
              </p>
              <Meter
                label={t("Memory")}
                value={percent(sample.memoryUsed, sample.memoryTotal)}
              />
              <Chart
                label="Recent memory utilization"
                values={history.map((h) => h.memory)}
              />
            </div>
            <div className="space-y-2 rounded-lg border p-3">
              <p className="text-sm font-medium">
                {t("Swap")} · {bytes(sample.swapUsed)} /{" "}
                {bytes(sample.swapTotal)}
              </p>
              <Meter
                label={t("Swap")}
                value={percent(sample.swapUsed, sample.swapTotal)}
              />
            </div>
            {sample.disks.map((d) => (
              <div key={d.mount} className="space-y-2 rounded-lg border p-3">
                <p className="break-all text-sm font-medium">
                  {t("Disk")} · {d.mount}
                </p>
                <p className="text-xs text-muted-foreground">
                  {bytes(d.available)} {t("free of")} {bytes(d.total)}
                </p>
                <Meter
                  label={d.mount}
                  value={percent(d.total - d.available, d.total)}
                />
                {snapshot?.disks.find((a) => a.mount === d.mount) &&
                  (() => {
                    const activity = snapshot.disks.find(
                      (a) => a.mount === d.mount,
                    )!;
                    return (
                      <p className="text-xs text-muted-foreground">
                        <Localized text={"Read"} />{" "}
                        {activity.readPerSecond === null
                          ? t("unavailable")
                          : bytes(activity.readPerSecond) + "/s"}{" "}
                        · {t("Write")}{" "}
                        {activity.writePerSecond === null
                          ? t("unavailable")
                          : bytes(activity.writePerSecond) + "/s"}
                      </p>
                    );
                  })()}
              </div>
            ))}
            {sample.networks.map((n) => (
              <div key={n.name} className="rounded-lg border p-3">
                <p className="text-sm font-medium">
                  {t("Network")} · {n.name}
                </p>
                <p className="text-xs text-muted-foreground">
                  <Localized text={"Receive"} /> {bytes(n.receivedPerSecond)}/s
                  · {t("Send")} {bytes(n.sentPerSecond)}/s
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
                <Localized
                  text={"Temperature sensors are unavailable on this system."}
                />
              </p>
            )}
            {snapshot?.gpus.map((gpu, i) => (
              <div key={i} className="space-y-1 rounded-lg border p-3">
                <p className="text-sm font-medium">{gpu.name}</p>
                <p className="text-xs text-muted-foreground">
                  {gpu.utilizationPercent === null
                    ? t("Utilization unavailable")
                    : `${gpu.utilizationPercent}%`}
                  {gpu.temperatureCelsius !== null &&
                    ` · ${gpu.temperatureCelsius} °C`}
                  {gpu.powerWatts !== null &&
                    ` · ${gpu.powerWatts.toFixed(1)} W`}
                </p>
                {gpu.memoryUsed !== null && gpu.memoryTotal !== null && (
                  <p className="text-xs text-muted-foreground">
                    VRAM {bytes(gpu.memoryUsed)} / {bytes(gpu.memoryTotal)}
                  </p>
                )}
              </div>
            ))}
            {!snapshot?.gpus.length && (
              <p className="text-xs text-muted-foreground">
                <Localized
                  text={"GPU telemetry is unavailable on this host."}
                />
              </p>
            )}
            {snapshot?.batteries.map((battery) => (
              <div
                key={battery.name}
                className="space-y-2 rounded-lg border p-3"
              >
                <p className="text-sm font-medium">
                  {battery.name} · {battery.percent.toFixed(0)}%
                  {battery.charging ? ` · ${t("Charging")}` : ""}
                </p>
                <Meter label={battery.name} value={battery.percent} />
              </div>
            ))}
            <p className="text-xs text-muted-foreground">
              {snapshot?.cpuModel} · {snapshot?.logicalCores}{" "}
              {t("logical cores")}
              {snapshot?.physicalCores
                ? ` · ${snapshot.physicalCores} ${t("physical cores")}`
                : ""}
              {snapshot?.operatingSystem
                ? ` · ${snapshot.operatingSystem}`
                : ""}
            </p>
            <p className="text-xs text-muted-foreground">
              {t("Uptime")} · {Math.floor(sample.uptimeSeconds / 3600)} h
            </p>
          </div>
        )}
      </CardContent>
    </Card>
  );
}

export function SystemMonitorPage() {
  const { t } = useLocale();
  const devices = useDevices();
  const [params] = useSearchParams();
  const paired =
    devices.status === "ready" ? devices.data.filter((d) => d.trusted) : [];
  const [selected, setSelected] = useState(() => params.get("device") ?? "");
  const [endpointOverride, setEndpoint] = useState<string | null>(null);
  const peer = paired.find((d) => d.deviceId === selected);
  const endpoint = endpointOverride ?? peer?.endpoint ?? "";
  const [section, setSection] = useState("metrics");
  const [managementOpened, setManagementOpened] = useState(false);
  const key = JSON.stringify([peer?.deviceId, endpoint.trim()]);
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader title="System Monitor" />
      <Tabs
        value={section}
        onValueChange={(value) => {
          setSection(value);
          if (value === "management") setManagementOpened(true);
        }}
        className="gap-4 p-6"
      >
        <div className="overflow-x-auto">
          <TabsList aria-label={t("System Monitor")}>
            <TabsTrigger value="metrics">{t("Metrics")}</TabsTrigger>
            <TabsTrigger value="processes">{t("Processes")}</TabsTrigger>
            <TabsTrigger value="management">
              {t("Remote management")}
            </TabsTrigger>
            <TabsTrigger value="permissions">
              {t("Permissions on this computer")}
            </TabsTrigger>
          </TabsList>
        </div>
        {section !== "permissions" && (
          <div className="flex flex-wrap items-center gap-3">
            <select
              aria-label={t("Monitor device")}
              className="h-9 min-w-48 max-w-full rounded-md border bg-background px-2 text-sm"
              value={selected}
              onChange={(e) => {
                setSelected(e.target.value);
                setEndpoint(null);
                setManagementOpened(section === "management");
              }}
            >
              <option value="">
                {t(section === "metrics" ? "This computer" : "Select a host")}
              </option>
              {selected && !peer && (
                <option value={selected} disabled>
                  {t(
                    devices.status === "loading"
                      ? "Loading…"
                      : "Device unavailable",
                  )}
                </option>
              )}
              {paired.map((d) => (
                <option key={d.deviceId} value={d.deviceId}>
                  {d.name}
                </option>
              ))}
            </select>
            {peer && (
              <Input
                aria-label={t("Host pairing address")}
                className="max-w-xs"
                value={endpoint}
                onChange={(e) => {
                  setEndpoint(e.target.value);
                  setManagementOpened(section === "management");
                }}
                placeholder="192.168.1.20:51820"
              />
            )}
            {devices.status === "error" && (
              <p role="alert" className="text-sm text-destructive">
                {devices.message}
              </p>
            )}
          </div>
        )}
        <TabsContent value="metrics">
          {(!selected || peer) && (
            <MetricsPanel
              key={key}
              peer={peer?.deviceId}
              endpoint={endpoint.trim()}
            />
          )}
        </TabsContent>
        <TabsContent value="processes">
          {peer ? (
            <ProcessPanel
              key={key}
              peer={peer.deviceId}
              endpoint={endpoint.trim()}
            />
          ) : (
            <p className="text-sm text-muted-foreground">
              {t(
                "Choose a paired host. Its local account must grant each operation.",
              )}
            </p>
          )}
        </TabsContent>
        {/* Keep an open terminal alive when switching views. */}
        <TabsContent
          value="management"
          forceMount
          className="space-y-4 data-[state=inactive]:hidden"
        >
          {managementOpened && (
            <ManagementPanel
              key={key}
              peer={peer?.deviceId}
              endpoint={endpoint.trim()}
              os={peer?.os}
            />
          )}
        </TabsContent>
        <TabsContent value="permissions">
          <HostPermissions />
        </TabsContent>
      </Tabs>
    </div>
  );
}
