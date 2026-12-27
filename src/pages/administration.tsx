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
import { useAdminStore } from "@/hooks/use-admin-workspace";
import {
  limit,
  validShortcut,
  type AdminDevice,
  type AdminSample,
} from "@/lib/admin-workspace";
import type { DeviceView } from "@/lib/tauri";

function History({ samples }: { samples: AdminSample[] }) {
  const last = samples.at(-1);
  if (!last)
    return <p className="text-sm text-muted-foreground">No samples yet.</p>;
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
        CPU {last.cpu.toFixed(0)}% · Memory {last.memory.toFixed(0)}%
        {last.disk !== null && ` · Fullest disk ${last.disk.toFixed(0)}%`}
      </p>
      <svg
        role="img"
        aria-label="Recent CPU and memory usage"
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
        Blue CPU · Gray memory · Last sample{" "}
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
        Remove settings and history
      </Button>
      <Button size="sm" variant="outline" onClick={() => setConfirm(false)}>
        Cancel
      </Button>
    </div>
  ) : (
    <Button size="sm" variant="ghost" onClick={() => setConfirm(true)}>
      Remove workspace settings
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
          {device.os} · {device.endpoint ?? "Address unavailable"}
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-4">
        {!settings && workspace.devices.length >= 32 && (
          <p role="status" className="text-sm text-muted-foreground">
            Workspace device limit reached.
          </p>
        )}
        <div className="flex flex-wrap gap-2">
          <Button asChild size="sm" variant="outline">
            <Link to={`/system-monitor?device=${device.deviceId}`}>
              Open management
            </Link>
          </Button>
          <select
            aria-label={`Group for ${device.name}`}
            className="rounded-md border bg-background px-2 text-sm"
            value={config.group}
            onChange={(e) => update({ group: e.target.value })}
          >
            <option value="">Ungrouped</option>
            {workspace.groups.map((group) => (
              <option key={group} value={group}>
                {group}
              </option>
            ))}
          </select>
        </div>
        <label className="flex items-center justify-between gap-3 text-sm">
          <span>Monitor and alert while Relay is open</span>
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
                  {key === "cpuLimit"
                    ? "CPU alert threshold"
                    : "Memory alert threshold"}{" "}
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
        <History samples={workspace.history[device.deviceId] ?? []} />
        {settings && <RemoveWorkspace peer={device.deviceId} />}
      </CardContent>
    </Card>
  );
}

function WorkspaceSettings() {
  const workspace = useAdminStore((s) => s.workspace);
  const change = useAdminStore((s) => s.change);
  const [group, setGroup] = useState("");
  const [label, setLabel] = useState("");
  const [command, setCommand] = useState("");
  return (
    <div className="grid gap-4 lg:grid-cols-2">
      <Card>
        <CardHeader>
          <CardTitle>Device groups</CardTitle>
          <CardDescription>
            Organize paired devices on this controller.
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
              aria-label="Group name"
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
              Add group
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
                Remove
              </Button>
            </div>
          ))}
        </CardContent>
      </Card>
      <Card>
        <CardHeader>
          <CardTitle>Terminal shortcuts</CardTitle>
          <CardDescription>
            Saved locally in plain text. Avoid passwords and tokens. Commands
            require confirmation in an authorized terminal.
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
              aria-label="Shortcut name"
              maxLength={64}
              value={label}
              onChange={(e) => setLabel(e.target.value)}
              placeholder="Service status"
            />
            <Input
              aria-label="Terminal command"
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
              Add shortcut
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
                Remove
              </Button>
            </div>
          ))}
        </CardContent>
      </Card>
    </div>
  );
}

export function AdministrationPage() {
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
  return (
    <div>
      <PageHeader
        title="Administration"
        description="Device dashboards, alerts and terminal shortcuts."
      />
      <div className="space-y-4 p-6">
        {storageError && (
          <div role="alert" className="space-y-2 text-sm text-destructive">
            <p>Workspace storage unavailable · {storageError}</p>
            {confirmReset ? (
              <>
                <Button
                  variant="destructive"
                  onClick={() => {
                    reset();
                    setConfirmReset(false);
                  }}
                >
                  Confirm reset
                </Button>
                <Button
                  variant="outline"
                  onClick={() => setConfirmReset(false)}
                >
                  Cancel
                </Button>
              </>
            ) : (
              <Button variant="outline" onClick={() => setConfirmReset(true)}>
                Reset workspace data
              </Button>
            )}
          </div>
        )}
        <WorkspaceSettings />
        <div className="flex items-center justify-between gap-3">
          <h2 className="text-lg font-semibold">Device dashboards</h2>
          <select
            aria-label="Filter device group"
            value={selectedGroup === null ? "" : "g:" + selectedGroup}
            onChange={(e) =>
              setGroup(e.target.value === "" ? null : e.target.value.slice(2))
            }
            className="rounded-md border bg-background p-2 text-sm"
          >
            <option value="">All devices</option>
            <option value="g:">Ungrouped</option>
            {workspace.groups.map((g) => (
              <option key={g} value={"g:" + g}>
                {g}
              </option>
            ))}
          </select>
        </div>
        {devices.status === "error" && <p role="alert">{devices.message}</p>}
        {!visible.length && (
          <p className="text-sm text-muted-foreground">
            No paired devices in this view.
          </p>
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
            workspace.devices
              .filter(
                (saved) =>
                  !paired.some((d) => d.deviceId === saved.peer) &&
                  (selectedGroup === null || saved.group === selectedGroup),
              )
              .map((saved) => (
                <Card key={saved.peer}>
                  <CardHeader>
                    <CardTitle>
                      {saved.name ?? saved.peer.slice(0, 12)}
                    </CardTitle>
                    <CardDescription>
                      Saved device · currently unavailable
                    </CardDescription>
                  </CardHeader>
                  <CardContent className="space-y-3">
                    <History samples={workspace.history[saved.peer] ?? []} />
                    <RemoveWorkspace peer={saved.peer} />
                  </CardContent>
                </Card>
              ))}
        </div>
        <Card>
          <CardHeader>
            <CardTitle>Recent alerts</CardTitle>
            <CardDescription>
              Threshold crossings from devices with monitoring enabled.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-2 text-sm">
            {!workspace.alerts.length && (
              <p className="text-muted-foreground">No alerts recorded.</p>
            )}
            {[...workspace.alerts].reverse().map((alert, index) => (
              <p key={`${alert.time}-${index}`}>
                {paired.find((d) => d.deviceId === alert.peer)?.name ??
                  alert.peer.slice(0, 12)}{" "}
                · {alert.message} · {new Date(alert.time).toLocaleString()}
              </p>
            ))}
          </CardContent>
        </Card>
      </div>
    </div>
  );
}
