import { lazy, Suspense, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Link } from "react-router-dom";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { useHost } from "@/hooks/use-host";
import { PowerPanel } from "@/components/power-panel";
import { errorMessage } from "@/lib/tauri";

const TerminalWorkspace = lazy(() =>
  import("@/components/terminal-workspace").then((m) => ({
    default: m.TerminalWorkspace,
  })),
);

interface Grants {
  metrics: boolean;
  terminal: boolean;
  power: boolean;
  services: boolean;
  processes: boolean;
  terminateProcesses: boolean;
  adminRead: boolean;
  adminControl: boolean;
}
const none: Grants = {
  metrics: false,
  terminal: false,
  power: false,
  services: false,
  processes: false,
  terminateProcesses: false,
  adminRead: false,
  adminControl: false,
};
const grantLabels = [
  ["metrics", "System metrics"],
  ["terminal", "Shell access"],
  ["power", "Power actions"],
  ["services", "Linux services and containers"],
  ["processes", "Process list"],
  ["terminateProcesses", "Process termination"],
  ["adminRead", "Server administration read access"],
  ["adminControl", "Server administration control"],
] as const;

export function HostPermissions() {
  const host = useHost();
  const [peer, setPeer] = useState("");
  const [grants, setGrants] = useState<Record<string, Grants>>({});
  const [draft, setDraft] = useState<Grants>(none);
  const [message, setMessage] = useState("");
  useEffect(() => {
    let active = true;
    invoke<Record<string, Grants>>("management_grants").then(
      (data) => {
        if (active) setGrants(data);
      },
      (e) => {
        if (active) setMessage(errorMessage(e));
      },
    );
    return () => {
      active = false;
    };
  }, []);
  const controllers = host.status === "ready" ? host.data.trusted : [];
  return (
    <Card>
      <CardHeader>
        <CardTitle>Permissions on this computer</CardTitle>
        <CardDescription>
          Grant individual capabilities to a paired controller. Shell access and
          Docker control run with the host account's privileges and may provide
          administrator access.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        {controllers.length ? (
          <>
            <select
              aria-label="Paired controller"
              className="w-full rounded-md border bg-background p-2 text-sm"
              value={peer}
              onChange={(e) => {
                setPeer(e.target.value);
                setDraft(grants[e.target.value] ?? none);
                setMessage("");
              }}
            >
              <option value="">Select a controller</option>
              {controllers.map((c) => (
                <option key={c.deviceId} value={c.deviceId}>
                  {c.name}
                </option>
              ))}
            </select>
            {peer && (
              <>
                {grantLabels.map(([key, title]) => (
                  <label
                    key={key}
                    className="flex items-center justify-between gap-3 text-sm"
                  >
                    {title}
                    <Switch
                      aria-label={title}
                      checked={draft[key]}
                      onCheckedChange={(v) => setDraft({ ...draft, [key]: v })}
                    />
                  </label>
                ))}
                <Button
                  onClick={() =>
                    void (async () => {
                      try {
                        await invoke("management_set_grants", {
                          peer,
                          grants: draft,
                        });
                        setGrants({ ...grants, [peer]: draft });
                        setMessage("Permissions saved");
                      } catch (e) {
                        setMessage(errorMessage(e));
                      }
                    })()
                  }
                >
                  Save permissions
                </Button>
              </>
            )}
          </>
        ) : (
          <p className="text-sm text-muted-foreground">
            Pair an incoming controller in{" "}
            <Link className="underline" to="/devices">
              Devices
            </Link>{" "}
            to configure permissions.
          </p>
        )}
        <p role="status" className="text-sm text-muted-foreground">
          {message}
        </p>
      </CardContent>
    </Card>
  );
}

type Engine = "docker" | "systemd";
type ServiceAction = "list" | "start" | "stop" | "restart";
type Response =
  | "completed"
  | { services: { output: string } }
  | { error: { message: string } };

export function ManagementPanel({
  peer,
  endpoint,
  os,
}: {
  peer?: string;
  endpoint: string;
  os?: string;
}) {
  const [output, setOutput] = useState("");
  const [message, setMessage] = useState("");
  const [engine, setEngine] = useState<Engine>("systemd");
  const [service, setService] = useState("");
  const [pendingService, setPendingService] =
    useState<Exclude<ServiceAction, "list">>();
  const [mac, setMac] = useState("");
  const [wakeAddress, setWakeAddress] = useState("");
  const ready = Boolean(peer && endpoint.trim());

  async function request(request: unknown) {
    if (!peer || !endpoint.trim()) return;
    setMessage("");
    try {
      const response = await invoke<Response>("management_request", {
        peer,
        endpoint: endpoint.trim(),
        request,
      });
      if (typeof response === "object" && "error" in response)
        throw new Error(response.error.message);
      if (typeof response === "object" && "services" in response)
        setOutput(response.services.output);
      else setMessage("Request accepted");
    } catch (e) {
      setMessage(errorMessage(e));
    }
  }
  return (
    <>
      <Card>
        <CardHeader>
          <CardTitle>Remote management</CardTitle>
          <CardDescription>
            Choose a paired host above. The host must grant each operation
            locally. Shell access runs as the host account.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-4">
          {!ready && (
            <p className="text-sm text-muted-foreground">
              Select a remote host to enable management.
            </p>
          )}
          <div className="space-y-2 border-t pt-4">
            <p className="text-sm font-medium">Linux services and containers</p>
            <select
              aria-label="Service manager"
              className="rounded-md border bg-background p-2 text-sm"
              value={engine}
              onChange={(e) => setEngine(e.target.value as Engine)}
            >
              <option value="systemd">systemd</option>
              <option value="docker">Docker</option>
            </select>
            <Input
              aria-label="Service or container name"
              placeholder="Service or container name"
              value={service}
              onChange={(e) => setService(e.target.value)}
            />
            <div className="flex flex-wrap gap-2">
              <Button
                variant="outline"
                disabled={!ready}
                onClick={() =>
                  void request({
                    services: { engine, action: "list", name: null },
                  })
                }
              >
                List
              </Button>
              {(["start", "stop", "restart"] as const).map((action) => (
                <Button
                  key={action}
                  variant="outline"
                  disabled={!ready || !service.trim()}
                  onClick={() => setPendingService(action)}
                >
                  {action[0]!.toUpperCase() + action.slice(1)}
                </Button>
              ))}
            </div>
            {pendingService && (
              <div className="flex flex-wrap items-center gap-2 text-sm">
                Confirm {pendingService} of {service}?
                <Button
                  onClick={() => {
                    void request({
                      services: {
                        engine,
                        action: pendingService,
                        name: service.trim(),
                      },
                    });
                    setPendingService(undefined);
                  }}
                >
                  Confirm
                </Button>
                <Button
                  variant="outline"
                  onClick={() => setPendingService(undefined)}
                >
                  Cancel
                </Button>
              </div>
            )}
          </div>
          {ready && peer && (
            <Suspense
              fallback={
                <p className="text-sm text-muted-foreground">
                  Loading terminal…
                </p>
              }
            >
              <TerminalWorkspace
                peer={peer}
                endpoint={endpoint.trim()}
                os={os}
              />
            </Suspense>
          )}
          {output && (
            <pre className="max-h-80 overflow-auto whitespace-pre-wrap break-all rounded-lg border bg-muted p-3 font-mono text-xs">
              {output}
            </pre>
          )}
          <p role="status" className="text-sm text-muted-foreground">
            {message}
          </p>
        </CardContent>
      </Card>
      {ready && peer && <PowerPanel peer={peer} endpoint={endpoint.trim()} />}
      <Card>
        <CardHeader>
          <CardTitle>Wake-on-LAN</CardTitle>
          <CardDescription>
            Send a local magic packet to a device's network address.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          <Input
            aria-label="MAC address"
            placeholder="00:11:22:33:44:55"
            value={mac}
            onChange={(e) => setMac(e.target.value)}
          />
          <Input
            aria-label="Wake destination"
            placeholder="192.168.1.255:9"
            value={wakeAddress}
            onChange={(e) => setWakeAddress(e.target.value)}
          />
          <Button
            disabled={!mac.trim() || !wakeAddress.trim()}
            onClick={() =>
              void (async () => {
                try {
                  await invoke("wake_device", {
                    mac: mac.trim(),
                    endpoint: wakeAddress.trim(),
                  });
                  setMessage("Wake packet sent");
                } catch (e) {
                  setMessage(errorMessage(e));
                }
              })()
            }
          >
            Send wake packet
          </Button>
        </CardContent>
      </Card>
    </>
  );
}
