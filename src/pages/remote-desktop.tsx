import { useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { Monitor, ShieldCheck } from "lucide-react";
import { PageHeader } from "@/components/layout/page-header";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Card,
  CardHeader,
  CardTitle,
  CardDescription,
  CardContent,
} from "@/components/ui/card";
import { Switch } from "@/components/ui/switch";
import {
  useSession,
  useSessionDisplays,
  type MonitorOption,
} from "@/hooks/use-session";
import { cn } from "cn";
import { useDevices } from "@/hooks/use-devices";
import { useHost } from "@/hooks/use-host";

/** Desktop streaming uses the UDP port immediately after the pairing port. */
function desktopAddress(endpoint: string): string {
  const separator = endpoint.lastIndexOf(":");
  const port = Number(endpoint.slice(separator + 1));
  if (separator < 0 || !Number.isInteger(port) || port < 1 || port >= 65535)
    return "";
  return `${endpoint.slice(0, separator)}:${port + 1}`;
}

function Layout({
  items,
  selected,
  choose,
}: {
  items: MonitorOption[];
  selected: string;
  choose: (id: string) => void;
}) {
  if (!items.length) return <p>No displays detected.</p>;
  const left = Math.min(...items.map((d) => d.x)),
    top = Math.min(...items.map((d) => d.y));
  const width = Math.max(...items.map((d) => d.x + d.width)) - left,
    height = Math.max(...items.map((d) => d.y + d.height)) - top;
  const scale = Math.min(380 / width, 145 / height);
  return (
    <>
      <div className="flex h-44 items-center justify-center rounded-lg border bg-muted/40">
        <div
          className="relative"
          style={{ width: width * scale, height: height * scale }}
        >
          {items.map((d, i) => (
            <Button
              key={d.id}
              type="button"
              aria-label={`Display ${i + 1} ${d.label}`}
              aria-pressed={selected === d.id}
              variant={selected === d.id ? "default" : "outline"}
              onClick={() => choose(d.id)}
              className="absolute border-2 p-0 text-lg"
              style={{
                left: (d.x - left) * scale,
                top: (d.y - top) * scale,
                width: d.width * scale,
                height: d.height * scale,
                transform: "scale(.96)",
              }}
            >
              {i + 1}
            </Button>
          ))}
        </div>
      </div>
      {items.map((d, i) => (
        <Button
          key={d.id}
          variant="ghost"
          type="button"
          className={cn(
            "flex w-full justify-start",
            selected === d.id && "bg-muted text-primary",
          )}
          onClick={() => choose(d.id)}
        >
          <Monitor />
          {i + 1} · {d.label}
          <span className="ml-auto text-xs">
            {d.width} × {d.height}
          </span>
        </Button>
      ))}
    </>
  );
}
const permissions = [
  [
    "control",
    "Keyboard and mouse",
    "Moving onto the assigned display routes input to the host. This grants full interactive access.",
  ],
  [
    "clipboard",
    "Shared clipboard",
    "Sync copied text and images, including sensitive content, up to 4 MiB.",
  ],
  [
    "files",
    "File exchange",
    "Allow both computers to send files to Relay Inbox. Limit of 1 GiB per direction.",
  ],
  [
    "audio",
    "System audio",
    "Play the host's system output on the controller. Audio may include private conversations.",
  ],
] as const;
function PairForm() {
  const { run, busy, live } = useSession();
  const displays = useSessionDisplays();
  const devices = useDevices();
  const hostStatus = useHost();
  const [params] = useSearchParams();
  const requested = params.get("device");
  const [host, setHost] = useState(false);
  const [selectedPeer, setPeer] = useState<string | null>(null);
  const [addressOverride, setAddress] = useState<string | null>(null);
  const [display, choose] = useState("");
  const [grants, setGrants] = useState({
    control: false,
    clipboard: false,
    files: false,
    audio: false,
  });
  const trusted = host
    ? hostStatus.status === "ready"
      ? hostStatus.data.trusted
      : []
    : devices.status === "ready"
      ? devices.data.filter((device) => device.trusted)
      : [];
  const peer =
    selectedPeer ??
    (!host && trusted.some((device) => device.deviceId === requested)
      ? (requested ?? "")
      : "");
  const remote =
    devices.status === "ready"
      ? devices.data.find((device) => device.deviceId === peer)
      : undefined;
  const address =
    addressOverride ??
    (host
      ? (hostStatus.status === "ready" &&
          desktopAddress(hostStatus.data.address ?? "")) ||
        "0.0.0.0:51821"
      : desktopAddress(remote?.endpoint ?? ""));
  const valid =
    trusted.some((device) => device.deviceId === peer) &&
    Boolean(address.trim() && display);
  return (
    <form
      className="grid items-start gap-4 lg:grid-cols-2"
      onSubmit={(e) => {
        e.preventDefault();
        if (valid && !busy)
          void run("session_start", {
            request: {
              host,
              address: address.trim(),
              peer,
              display,
              ...grants,
            },
          });
      }}
    >
      <Card>
        <CardHeader>
          <CardTitle>Start a desktop session</CardTitle>
          <CardDescription>
            Choose a previously paired computer. The host must also authorize
            this session.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-4 text-sm">
          <div className="flex gap-2">
            {[false, true].map((value) => (
              <Button
                type="button"
                key={String(value)}
                disabled={value ? live.length > 0 : live.some((s) => s.host)}
                variant={host === value ? "default" : "outline"}
                aria-pressed={host === value}
                onClick={() => {
                  setHost(value);
                  setAddress(null);
                  setPeer(value ? "" : null);
                  setGrants({
                    control: false,
                    clipboard: false,
                    files: false,
                    audio: false,
                  });
                }}
              >
                {value ? "Share this PC" : "View another PC"}
              </Button>
            ))}
          </div>
          <label className="block space-y-1">
            <span>Paired computer</span>
            <select
              className="h-9 w-full rounded-md border bg-background px-3 text-sm"
              value={peer}
              onChange={(event) => {
                const id = event.target.value;
                setPeer(id);
                if (!host && devices.status === "ready") {
                  setAddress(null);
                }
              }}
            >
              <option value="">Select a trusted computer</option>
              {trusted.map((device) => (
                <option key={device.deviceId} value={device.deviceId}>
                  {device.name}
                </option>
              ))}
            </select>
          </label>
          {trusted.length === 0 && (
            <p className="text-xs text-muted-foreground">
              Pair a computer first in{" "}
              <Link to="/devices" className="text-primary underline">
                Devices
              </Link>
              .
            </p>
          )}
          {(devices.status === "error" || hostStatus.status === "error") && (
            <p role="alert" className="text-xs text-destructive">
              {devices.status === "error"
                ? devices.message
                : hostStatus.status === "error"
                  ? hostStatus.message
                  : ""}
            </p>
          )}
          <label className="block space-y-1">
            <span>
              {host ? "Local listen address" : "Host IP address and port"}
            </span>
            <Input
              value={address}
              onChange={(e) => setAddress(e.target.value)}
              placeholder="192.168.1.20:51821"
            />
          </label>
          <p className="text-xs text-muted-foreground">
            {host
              ? "0.0.0.0 listens on all IPv4 interfaces for two minutes. Use a specific local IP to restrict the listener."
              : "The default is the pairing port plus one. Edit for a reachable LAN or VPN address, such as [address]:port."}
          </p>
          <div className="space-y-3 border-t pt-4">
            {permissions.map(([key, title, description]) => (
              <label key={key} className="flex items-start gap-4">
                <span className="flex-1">
                  {title}
                  <span className="mt-1 block text-xs text-muted-foreground">
                    {description}
                  </span>
                </span>
                <Switch
                  aria-label={title}
                  checked={grants[key]}
                  onCheckedChange={(v) => setGrants({ ...grants, [key]: v })}
                />
              </label>
            ))}
          </div>
        </CardContent>
      </Card>
      <Card>
        <CardHeader>
          <CardTitle>
            {host ? "Display to share" : "Assign a local display"}
          </CardTitle>
          <CardDescription>
            {host
              ? "Only the selected display is streamed."
              : "The session fills the selected physical monitor."}
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          {displays.status === "ready" ? (
            <Layout items={displays.data} selected={display} choose={choose} />
          ) : (
            <p>
              {displays.status === "loading"
                ? "Reading layout…"
                : displays.message}
            </p>
          )}
          <p className="text-xs leading-relaxed text-muted-foreground">
            Both sides must enable each permission. During control, press Ctrl +
            Alt + Shift + F12 to end the session. Use only with a trusted
            computer.
          </p>
          <Button type="submit" disabled={!valid || busy} className="w-full">
            <ShieldCheck />
            {host
              ? "Allow this peer to view my screen"
              : "Connect to verified host"}
          </Button>
        </CardContent>
      </Card>
    </form>
  );
}
export function RemoteDesktopPage() {
  const { session, sessions, live, selectSession, error, run, busy } =
    useSession();
  return (
    <div>
      <PageHeader
        title="Remote Desktop"
        description="Direct encrypted sessions over QUIC and TLS 1.3."
      />
      <div className="space-y-4 p-6">
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        {sessions.map((s) => (
          <Card key={s.id}>
            <CardHeader>
              <CardTitle>
                {s.host ? "Sharing" : "Viewing"} · {s.display}
              </CardTitle>
              <CardDescription>{s.detail}</CardDescription>
            </CardHeader>
            <CardContent className="space-y-4 text-sm">
              <p className="break-all font-mono text-xs">{s.peer}</p>
              {s.phase === "connected" && (
                <>
                  <p>
                    {s.frames} frames {s.host ? "sent" : "presented"}
                  </p>
                  {permissions.map(([key, title]) => (
                    <p key={key}>
                      {title} · {s[key] ? "Enabled" : "Off"}
                    </p>
                  ))}
                </>
              )}
              <p>
                Press Ctrl + Alt + Shift + F12 during control for emergency
                release.
              </p>
              {s.phase === "error" && (
                <p role="alert" className="text-destructive">
                  {s.detail}
                </p>
              )}
              {s.phase !== "error" && (
                <div className="flex gap-2">
                  <Button
                    variant="outline"
                    disabled={session?.id === s.id}
                    onClick={() => selectSession(s.id)}
                  >
                    Select session
                  </Button>
                  <Button
                    variant="destructive"
                    disabled={busy}
                    onClick={() => void run("session_stop", { id: s.id })}
                  >
                    Disconnect
                  </Button>
                </div>
              )}
            </CardContent>
          </Card>
        ))}
        {session && !live.some((s) => s.host) ? (
          <PairForm />
        ) : !session && !error ? (
          "Loading…"
        ) : null}
      </div>
    </div>
  );
}
