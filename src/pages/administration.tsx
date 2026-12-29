import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Localized } from "@/components/localized";
import { useState } from "react";
import { Link } from "react-router-dom";
import { PageHeader } from "@/components/layout/page-header";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { useDevices } from "@/hooks/use-devices";
import { useLocale } from "@/hooks/use-locale";
import { useAdminStore } from "@/hooks/use-admin-workspace";
import {
  limit,
  validShortcut,
  type AdminDevice,
  type AdminSample,
} from "@/lib/admin-workspace";
import type { DeviceView } from "@/lib/tauri";

function History({ samples }: { samples: AdminSample[] }) {
  const { t } = useLocale();
  const last = samples.at(-1);
  if (!last)
    return (
      <p className="text-sm text-muted-foreground">
        <Localized text={"No samples yet."} />
      </p>
    );
  const points = (kind: "cpu" | "memory") =>
    samples
      .map(
        (sample, index) =>
          `${samples.length < 2 ? 0 : (index * 100) / (samples.length - 1)},${100 - sample[kind]}`,
      )
      .join(" ");
  return (
    <div className="space-y-2">
      <p className="text-sm">
        CPU {last.cpu.toFixed(0)}% · {t("Memory")} {last.memory.toFixed(0)}%
        {last.disk !== null &&
          ` · ${t("Fullest disk")} ${last.disk.toFixed(0)}%`}
      </p>
      <svg
        role="img"
        aria-label={t("Recent CPU and memory usage")}
        viewBox="0 0 100 100"
        preserveAspectRatio="none"
        className="h-20 w-full rounded-md bg-muted/40"
      >
        <polyline
          points={points("cpu")}
          fill="none"
          stroke="currentColor"
          className="text-primary"
          strokeWidth="2"
          vectorEffect="non-scaling-stroke"
        />
        <polyline
          points={points("memory")}
          fill="none"
          stroke="currentColor"
          className="text-muted-foreground"
          strokeWidth="2"
          vectorEffect="non-scaling-stroke"
        />
      </svg>
      <p className="text-xs text-muted-foreground">
        {t("Blue CPU · Gray memory · Last sample")}{" "}
        {new Date(last.time).toLocaleString()}
      </p>
    </div>
  );
}

function RemoveWorkspace({ peer }: { peer: string }) {
  const change = useAdminStore((s) => s.change);
  const [confirm, setConfirm] = useState(false);
  function remove() {
    change((current) => {
      const history = { ...current.history };
      delete history[peer];
      return {
        ...current,
        history,
        devices: current.devices.filter((d) => d.peer !== peer),
        alerts: current.alerts.filter((a) => a.peer !== peer),
      };
    });
  }
  return confirm ? (
    <div className="flex flex-wrap gap-2 text-sm">
      <Button size="sm" variant="destructive" onClick={remove}>
        <Localized text={"Remove settings and history"} />
      </Button>
      <Button size="sm" variant="outline" onClick={() => setConfirm(false)}>
        <Localized text={"Cancel"} />
      </Button>
    </div>
  ) : (
    <Button size="sm" variant="ghost" onClick={() => setConfirm(true)}>
      <Localized text={"Remove workspace settings"} />
    </Button>
  );
}

function DeviceDashboard({
  device,
  settings,
}: {
  device: DeviceView;
  settings: AdminDevice | undefined;
}) {
  const { t } = useLocale();
  const workspace = useAdminStore((s) => s.workspace);
  const change = useAdminStore((s) => s.change);
  const status = useAdminStore((s) => s.status[device.deviceId]);
  const config: AdminDevice = settings ?? {
    peer: device.deviceId,
    name: device.name.slice(0, 256),
    group: "",
    monitor: false,
    cpuLimit: 90,
    memoryLimit: 90,
  };
  function update(patch: Partial<AdminDevice>) {
    if (!settings && workspace.devices.length >= 32) return;
    change((current) => ({
      ...current,
      devices: [
        ...current.devices.filter((d) => d.peer !== device.deviceId),
        { ...config, ...patch },
      ],
    }));
  }
  return (
    <Card>
      <CardHeader>
        <CardTitle>{device.name}</CardTitle>
        <CardDescription>
          {device.os} · {device.endpoint ?? t("Address unavailable")}
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-4">
        {!settings && workspace.devices.length >= 32 && (
          <p role="status" className="text-sm text-muted-foreground">
            {t("Workspace device limit reached.")}
          </p>
        )}
        <div className="flex flex-wrap gap-2">
          <Button asChild size="sm" variant="outline">
            <Link to={`/system-monitor?device=${device.deviceId}`}>
              <Localized text={"Open management"} />
            </Link>
          </Button>
          <select
            aria-label={`${t("Group for")} ${device.name}`}
            className="rounded-md border bg-background px-2 text-sm"
            value={config.group}
            onChange={(e) => update({ group: e.target.value })}
          >
            <option value="">{t("Ungrouped")}</option>
            {workspace.groups.map((group) => (
              <option key={group} value={group}>
                {group}
              </option>
            ))}
          </select>
        </div>
        <label className="flex items-center justify-between gap-3 text-sm">
          <span>
            <Localized text={"Monitor and alert while Relay is open"} />
          </span>
          <Switch
            disabled={!settings && workspace.devices.length >= 32}
            checked={config.monitor}
            onCheckedChange={(monitor) => update({ monitor })}
          />
        </label>
        {config.monitor && (
          <div className="grid gap-3 sm:grid-cols-2">
            {(["cpuLimit", "memoryLimit"] as const).map((key) => (
              <label key={key} className="space-y-1 text-sm">
                <span>
                  {t(
                    key === "cpuLimit"
                      ? "CPU alert threshold"
                      : "Memory alert threshold",
                  )}{" "}
                  (%)
                </span>
                <Input
                  type="number"
                  min={1}
                  max={100}
                  value={config[key]}
                  onChange={(e) =>
                    update({ [key]: limit(Number(e.target.value)) })
                  }
                />
              </label>
            ))}
          </div>
        )}
        {status?.kind === "error" && config.monitor && (
          <p role="status" className="text-sm text-destructive">
            {status.message}
          </p>
        )}
        {(config.monitor || !!workspace.history[device.deviceId]?.length) && (
          <History samples={workspace.history[device.deviceId] ?? []} />
        )}
        {settings && <RemoveWorkspace peer={device.deviceId} />}
      </CardContent>
    </Card>
  );
}

function WorkspaceSettings() {
  const { t } = useLocale();
  const workspace = useAdminStore((s) => s.workspace);
  const change = useAdminStore((s) => s.change);
  const [group, setGroup] = useState("");
  const [label, setLabel] = useState("");
  const [command, setCommand] = useState("");
  return (
    <div className="grid gap-4 lg:grid-cols-2">
      <Card>
        <CardHeader>
          <CardTitle>
            <Localized text={"Device groups"} />
          </CardTitle>
          <CardDescription>
            <Localized text={"Organize paired devices on this controller."} />
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          <form
            className="flex gap-2"
            onSubmit={(e) => {
              e.preventDefault();
              const name = group.trim();
              if (
                !name ||
                name.length > 64 ||
                workspace.groups.includes(name) ||
                workspace.groups.length >= 32
              )
                return;
              change((s) => ({ ...s, groups: [...s.groups, name] }));
              setGroup("");
            }}
          >
            <Input
              aria-label={t("Group name")}
              maxLength={64}
              value={group}
              onChange={(e) => setGroup(e.target.value)}
            />
            <Button
              disabled={
                !group.trim() ||
                workspace.groups.includes(group.trim()) ||
                workspace.groups.length >= 32
              }
            >
              <Localized text={"Add group"} />
            </Button>
          </form>
          {workspace.groups.map((name) => (
            <div
              key={name}
              className="flex items-center justify-between text-sm"
            >
              <span>{name}</span>
              <Button
                size="sm"
                variant="ghost"
                onClick={() =>
                  change((s) => ({
                    ...s,
                    groups: s.groups.filter((g) => g !== name),
                    devices: s.devices.map((d) =>
                      d.group === name ? { ...d, group: "" } : d,
                    ),
                  }))
                }
              >
                <Localized text={"Remove"} />
              </Button>
            </div>
          ))}
        </CardContent>
      </Card>
      <Card>
        <CardHeader>
          <CardTitle>
            <Localized text={"Terminal shortcuts"} />
          </CardTitle>
          <CardDescription>
            <Localized
              text={
                "Saved locally in plain text. Avoid passwords and tokens. Commands require confirmation in an authorized terminal."
              }
            />
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          <form
            className="space-y-2"
            onSubmit={(e) => {
              e.preventDefault();
              if (
                !validShortcut(label, command) ||
                workspace.shortcuts.length >= 32
              )
                return;
              change((s) => ({
                ...s,
                shortcuts: [
                  ...s.shortcuts,
                  {
                    id: crypto.randomUUID(),
                    label: label.trim(),
                    command: command.trim(),
                  },
                ],
              }));
              setLabel("");
              setCommand("");
            }}
          >
            <Input
              aria-label={t("Shortcut name")}
              maxLength={64}
              value={label}
              onChange={(e) => setLabel(e.target.value)}
              placeholder={t("Service status")}
            />
            <Input
              aria-label={t("Terminal command")}
              maxLength={1024}
              value={command}
              onChange={(e) => setCommand(e.target.value)}
              placeholder="systemctl status nginx"
            />
            <Button
              disabled={
                !validShortcut(label, command) ||
                workspace.shortcuts.length >= 32
              }
            >
              <Localized text={"Add shortcut"} />
            </Button>
          </form>
          {workspace.shortcuts.map((shortcut) => (
            <div
              key={shortcut.id}
              className="flex items-center justify-between gap-2 text-sm"
            >
              <span className="min-w-0">
                <span className="block font-medium">{shortcut.label}</span>
                <code className="break-all text-xs text-muted-foreground">
                  {shortcut.command}
                </code>
              </span>
              <Button
                size="sm"
                variant="ghost"
                onClick={() =>
                  change((s) => ({
                    ...s,
                    shortcuts: s.shortcuts.filter((c) => c.id !== shortcut.id),
                  }))
                }
              >
                <Localized text={"Remove"} />
              </Button>
            </div>
          ))}
        </CardContent>
      </Card>
    </div>
  );
}

export function AdministrationPage() {
  const { t } = useLocale();
  const devices = useDevices();
  const workspace = useAdminStore((s) => s.workspace);
  const storageError = useAdminStore((s) => s.storageError);
  const reset = useAdminStore((s) => s.reset);
  const [group, setGroup] = useState<string | null>(null);
  const [confirmReset, setConfirmReset] = useState(false);
  const paired =
    devices.status === "ready" ? devices.data.filter((d) => d.trusted) : [];
  const selectedGroup =
    group !== null && (group === "" || workspace.groups.includes(group))
      ? group
      : null;
  const visible = paired.filter(
    (device) =>
      selectedGroup === null ||
      (workspace.devices.find((d) => d.peer === device.deviceId)?.group ??
        "") === selectedGroup,
  );
  const unavailable = workspace.devices.filter(
    (saved) =>
      !paired.some((d) => d.deviceId === saved.peer) &&
      (selectedGroup === null || saved.group === selectedGroup),
  );
  return (
    <div>
      <PageHeader
        title="Administration"
        description="Device dashboards, alerts and terminal shortcuts."
      />
      <div className="space-y-4 p-6">
        {storageError && (
          <div role="alert" className="space-y-2 text-sm text-destructive">
            <p>
              {t("Workspace storage unavailable")} · {storageError}
            </p>
            {confirmReset ? (
              <>
                <Button
                  variant="destructive"
                  onClick={() => {
                    reset();
                    setConfirmReset(false);
                  }}
                >
                  <Localized text={"Confirm reset"} />
                </Button>
                <Button
                  variant="outline"
                  onClick={() => setConfirmReset(false)}
                >
                  <Localized text={"Cancel"} />
                </Button>
              </>
            ) : (
              <Button variant="outline" onClick={() => setConfirmReset(true)}>
                <Localized text={"Reset workspace data"} />
              </Button>
            )}
          </div>
        )}
        <Tabs defaultValue="dashboards" className="gap-4">
          <div className="overflow-x-auto">
            <TabsList aria-label={t("Administration")}>
              <TabsTrigger value="dashboards">
                {t("Device dashboards")}
              </TabsTrigger>
              <TabsTrigger value="alerts">
                {t("Recent alerts")}
                {workspace.alerts.length > 0 && (
                  <span className="ml-1 text-xs tabular-nums">
                    {workspace.alerts.length}
                  </span>
                )}
              </TabsTrigger>
              <TabsTrigger value="settings">{t("Settings")}</TabsTrigger>
            </TabsList>
          </div>
          <TabsContent value="dashboards" className="space-y-4">
            {workspace.groups.length > 0 && (
              <div className="flex items-center justify-between gap-3">
                <select
                  aria-label={t("Filter device group")}
                  value={selectedGroup === null ? "" : "g:" + selectedGroup}
                  onChange={(e) =>
                    setGroup(
                      e.target.value === "" ? null : e.target.value.slice(2),
                    )
                  }
                  className="rounded-md border bg-background p-2 text-sm"
                >
                  <option value="">{t("All devices")}</option>
                  <option value="g:">{t("Ungrouped")}</option>
                  {workspace.groups.map((g) => (
                    <option key={g} value={"g:" + g}>
                      {g}
                    </option>
                  ))}
                </select>
              </div>
            )}
            {devices.status === "loading" && (
              <p role="status">{t("Loading…")}</p>
            )}
            {devices.status === "error" && (
              <p role="alert">{devices.message}</p>
            )}
            {devices.status === "ready" &&
              !visible.length &&
              !unavailable.length && (
                <Card>
                  <CardContent className="flex flex-col items-center gap-3 py-8 text-sm text-muted-foreground">
                    {t("No paired devices in this view.")}
                    <Button asChild variant="outline">
                      <Link to="/devices">{t("Devices")}</Link>
                    </Button>
                  </CardContent>
                </Card>
              )}
            <div className="grid gap-4 lg:grid-cols-2">
              {visible.map((device) => (
                <DeviceDashboard
                  key={device.deviceId}
                  device={device}
                  settings={workspace.devices.find(
                    (d) => d.peer === device.deviceId,
                  )}
                />
              ))}
              {devices.status === "ready" &&
                unavailable.map((saved) => (
                  <Card key={saved.peer}>
                    <CardHeader>
                      <CardTitle>
                        {saved.name ?? saved.peer.slice(0, 12)}
                      </CardTitle>
                      <CardDescription>
                        <Localized
                          text={"Saved device · currently unavailable"}
                        />
                      </CardDescription>
                    </CardHeader>
                    <CardContent className="space-y-3">
                      <History samples={workspace.history[saved.peer] ?? []} />
                      <RemoveWorkspace peer={saved.peer} />
                    </CardContent>
                  </Card>
                ))}
            </div>
          </TabsContent>
          <TabsContent value="alerts">
            {" "}
            <Card>
              <CardHeader>
                <CardTitle>
                  <Localized text={"Recent alerts"} />
                </CardTitle>
                <CardDescription>
                  <Localized
                    text={
                      "Threshold crossings from devices with monitoring enabled."
                    }
                  />
                </CardDescription>
              </CardHeader>
              <CardContent className="space-y-2 text-sm">
                {!workspace.alerts.length && (
                  <p className="text-muted-foreground">
                    <Localized text={"No alerts recorded."} />
                  </p>
                )}
                {[...workspace.alerts].reverse().map((alert, index) => (
                  <p key={`${alert.time}-${index}`}>
                    {paired.find((d) => d.deviceId === alert.peer)?.name ??
                      alert.peer.slice(0, 12)}{" "}
                    · {alert.message}{" "}
                    <span className="block text-xs text-muted-foreground">
                      {new Date(alert.time).toLocaleString()}
                    </span>
                  </p>
                ))}
              </CardContent>
            </Card>
          </TabsContent>
          <TabsContent value="settings">
            <WorkspaceSettings />
          </TabsContent>
        </Tabs>
      </div>
    </div>
  );
}
