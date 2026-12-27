import { useState } from "react";
import { LockKeyhole, Monitor, ShieldCheck } from "lucide-react";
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
] as const;
function PairForm({ fingerprint }: { fingerprint: string }) {
  const { run, busy } = useSession();
  const displays = useSessionDisplays();
  const [host, setHost] = useState(false);
  const [peer, setPeer] = useState("");
  const [address, setAddress] = useState("");
  const [display, choose] = useState("");
  const [grants, setGrants] = useState({
    control: false,
    clipboard: false,
    files: false,
  });
  const valid =
    /^[a-f0-9]{64}$/.test(peer) &&
    peer !== fingerprint &&
    address.trim() &&
    display;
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
          <CardTitle>Pair for one session</CardTitle>
          <CardDescription>
            Exchange both fingerprints in person or over a trusted channel.
            Start sharing on the host first.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-4 text-sm">
          <div className="flex gap-2">
            {[false, true].map((value) => (
              <Button
                type="button"
                key={String(value)}
                variant={host === value ? "default" : "outline"}
                aria-pressed={host === value}
                onClick={() => {
                  setHost(value);
                  setAddress(value ? "0.0.0.0:51821" : "");
                  setGrants({ control: false, clipboard: false, files: false });
                }}
              >
                {value ? "Share this PC" : "View another PC"}
              </Button>
            ))}
          </div>
          <div className="space-y-1">
            <span className="flex items-center gap-2">
              <LockKeyhole className="size-4" />
              This computer’s fingerprint
            </span>
            <code className="block select-all break-all rounded-md bg-muted p-3 text-xs leading-5">
              {fingerprint}
            </code>
          </div>
          <label className="block space-y-1">
            <span>Other computer’s fingerprint</span>
            <Input
              autoComplete="off"
              className="font-mono"
              placeholder="64 hexadecimal characters"
              value={peer}
              onChange={(e) => setPeer(e.target.value.trim().toLowerCase())}
            />
          </label>
          {peer && (!/^[a-f0-9]{64}$/.test(peer) || peer === fingerprint) && (
            <p className="text-xs text-destructive">
              Enter the full fingerprint from the other computer.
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
              : "Use a reachable LAN or VPN address. For IPv6, use [address]:port."}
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
  const { session: s, error, active, run, busy } = useSession();
  return (
    <div>
      <PageHeader
        title="Remote Desktop"
        description="Direct encrypted sessions over QUIC and TLS 1.3."
      />
      <div className="space-y-4 p-6">
        {(error || s?.phase === "error") && (
          <p role="alert" className="text-sm text-destructive">
            {error || s?.detail}
          </p>
        )}
        {s && active ? (
          <Card>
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
              <Button
                variant="destructive"
                disabled={busy}
                onClick={() => void run("session_stop")}
              >
                Disconnect
              </Button>
            </CardContent>
          </Card>
        ) : s ? (
          <PairForm key={s.fingerprint} fingerprint={s.fingerprint} />
        ) : (
          !error && "Loading…"
        )}
      </div>
    </div>
  );
}
