import { useEffect, useRef, useState, type FormEvent } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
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
import { errorMessage } from "@/lib/tauri";

interface Grants {
  metrics: boolean;
  terminal: boolean;
  power: boolean;
  services: boolean;
}
const none: Grants = {
  metrics: false,
  terminal: false,
  power: false,
  services: false,
};
const grantLabels = [
  ["metrics", "System metrics"],
  ["terminal", "Shell access"],
  ["power", "Power actions"],
  ["services", "Linux services and containers"],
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
          Grant individual capabilities to a paired controller. Shell access
          runs with this account's privileges.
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

type Power = "shutdown" | "restart" | "sleep";
type Engine = "docker" | "systemd";
type ServiceAction = "list" | "start" | "stop" | "restart";
type Response =
  | "completed"
  | { services: { output: string } }
  | { error: { message: string } };

export function ManagementPanel({
  peer,
  endpoint,
}: {
  peer?: string;
  endpoint: string;
}) {
  const [terminal, setTerminal] = useState(false);
  const [line, setLine] = useState("");
  const [output, setOutput] = useState("");
  const [message, setMessage] = useState("");
  const [power, setPower] = useState<Power>();
  const [engine, setEngine] = useState<Engine>("systemd");
  const [service, setService] = useState("");
  const [pendingService, setPendingService] =
    useState<Exclude<ServiceAction, "list">>();
  const [mac, setMac] = useState("");
  const [wakeAddress, setWakeAddress] = useState("");
  const opened = useRef(false);
  const mounted = useRef(false);
  const ready = Boolean(peer && endpoint.trim());

  useEffect(() => {
    mounted.current = true;
    let disposed = false;
    const stops: (() => void)[] = [];
    for (const [event, handler] of [
      [
        "terminal-output",
        (data: string) => setOutput((old) => (old + data).slice(-32768)),
      ],
      [
        "terminal-ended",
        (data: string) => {
          opened.current = false;
          setTerminal(false);
          setMessage(data);
        },
      ],
    ] as const) {
      listen<string>(event, (e) => handler(e.payload)).then(
        (stop) => {
          if (disposed) stop();
          else stops.push(stop);
        },
        (e) => {
          if (!disposed) setMessage(errorMessage(e));
        },
      );
    }
    return () => {
      mounted.current = false;
      disposed = true;
      stops.forEach((stop) => stop());
      if (opened.current) {
        opened.current = false;
        void invoke("terminal_stop");
      }
    };
  }, []);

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
  async function startTerminal() {
    if (!peer) return;
    setMessage("");
    try {
      await invoke("terminal_start", { peer, endpoint: endpoint.trim() });
      opened.current = true;
      if (!mounted.current) {
        await invoke("terminal_stop");
        return;
      }
      setOutput("");
      setTerminal(true);
    } catch (e) {
      setMessage(errorMessage(e));
    }
  }
  async function sendLine(e: FormEvent) {
    e.preventDefault();
    if (!line.trim()) return;
    try {
      await invoke("terminal_send", { data: line + "\n" });
      setOutput((old) => (old + "\n> " + line + "\n").slice(-32768));
      setLine("");
    } catch (error) {
      setMessage(errorMessage(error));
    }
  }
  async function stopTerminal() {
    try {
      await invoke("terminal_stop");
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
          <div className="flex flex-wrap gap-2">
            <Button
              disabled={!ready || terminal}
              onClick={() => void startTerminal()}
            >
              Open terminal
            </Button>
            {terminal && (
              <Button variant="outline" onClick={() => void stopTerminal()}>
                Close terminal
              </Button>
            )}
            {(["shutdown", "restart", "sleep"] as const).map((a) => (
              <Button
                key={a}
                variant="outline"
                disabled={!ready || terminal}
                onClick={() => setPower(a)}
              >
                {a[0]!.toUpperCase() + a.slice(1)}
              </Button>
            ))}
          </div>
          {power && (
            <div className="flex flex-wrap items-center gap-2 rounded-md border p-3 text-sm">
              <span>Confirm {power} on the selected host?</span>
              <Button
                variant="destructive"
                onClick={() => {
                  void request({ power: { action: power } });
                  setPower(undefined);
                }}
              >
                Confirm
              </Button>
              <Button variant="outline" onClick={() => setPower(undefined)}>
                Cancel
              </Button>
            </div>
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
                disabled={!ready || terminal}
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
                  disabled={!ready || !service.trim() || terminal}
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
          {(terminal || output) && (
            <pre className="max-h-80 overflow-auto whitespace-pre-wrap break-all rounded-lg border bg-muted p-3 font-mono text-xs">
              {output || "Terminal connected"}
            </pre>
          )}
          {terminal && (
            <form className="flex gap-2" onSubmit={(e) => void sendLine(e)}>
              <Input
                aria-label="Shell command"
                placeholder="Enter a shell command"
                maxLength={4000}
                value={line}
                onChange={(e) => setLine(e.target.value)}
              />
              <Button type="submit" disabled={!line.trim()}>
                Send
              </Button>
            </form>
          )}
          <p role="status" className="text-sm text-muted-foreground">
            {message}
          </p>
        </CardContent>
      </Card>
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
