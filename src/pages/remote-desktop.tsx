import {
  canRouteInput,
  readControl,
  saveControl,
} from "@/lib/control-preference";
import { useAppInfo } from "@/hooks/use-app-info";
import { useViewerMode } from "@/hooks/use-viewer-mode";
import { ViewerMode } from "@/components/viewer-mode";
import { useId, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";
import { ConnectionOptions } from "@/components/connection-options";
import {
  Activity,
  Monitor,
  ShieldCheck,
  Network,
  Plus,
  SlidersHorizontal,
} from "lucide-react";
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
import { useSession, useSessionDisplays } from "@/hooks/use-session";
import { DisplayLayout } from "@/components/display-layout";
import { useDevices } from "@/hooks/use-devices";
import { useHost } from "@/hooks/use-host";
import { AudioOptionsPanel } from "@/components/audio-options";
import { DEFAULT_AUDIO } from "@/lib/audio";
import { VideoOptions } from "@/components/video-options";
import { KeyboardOptions } from "@/components/keyboard-options";
import type { KeyboardMapping } from "@/lib/keyboard";
import type { VideoProfile } from "@/lib/video";
import { useLocale } from "@/hooks/use-locale";
import { ScreenSwitcher } from "@/components/screen-switcher";
import { relayId } from "@/lib/device-id";

/** Desktop streaming uses the UDP port immediately after the pairing port. */
function desktopAddress(endpoint: string): string {
  const separator = endpoint.lastIndexOf(":");
  const port = Number(endpoint.slice(separator + 1));
  if (separator < 0 || !Number.isInteger(port) || port < 1 || port >= 65535)
    return "";
  return `${endpoint.slice(0, separator)}:${port + 1}`;
}

function hostAddress(
  endpoint: string,
  used: (number | null | undefined)[],
): string {
  const initial = desktopAddress(endpoint) || "0.0.0.0:51821";
  const separator = initial.lastIndexOf(":");
  let port = Number(initial.slice(separator + 1));
  while (used.includes(port) && port < 65535) port++;
  return used.includes(port) ? "" : `${initial.slice(0, separator)}:${port}`;
}

const EMPTY_GRANTS = {
  control: false,
  gamepad: false,
  clipboard: false,
  files: false,
  clipboardFiles: false,
  audio: false,
  microphone: false,
};

const permissions = [
  [
    "control",
    "Keyboard and mouse",
    "Moving onto the assigned display routes input to the host. This grants full interactive access.",
  ],
  [
    "gamepad",
    "Gamepad forwarding",
    "The first compatible controller is read without blocking local apps. Both computers must enable forwarding. The host needs an existing virtual gamepad driver or Linux uinput access. Only one session can use a gamepad at a time. Disconnect or stop sharing to end forwarding.",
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
    "clipboardFiles",
    "Copied files",
    "Also sync copied regular files. Requires shared clipboard and file exchange on both computers.",
  ],
  [
    "audio",
    "System audio",
    "Play the host's system output on the controller. Audio may include private conversations.",
  ],
  [
    "microphone",
    "Controller microphone",
    "Send the controller's microphone to this host for playback. Both computers must enable this permission.",
  ],
] as const;
function PairForm({ devices }: { devices: ReturnType<typeof useDevices> }) {
  const { t } = useLocale();
  const mode = useViewerMode();
  const permissionId = useId();
  const { run, busy, live } = useSession();
  const displays = useSessionDisplays();

  const hostStatus = useHost();
  const [params] = useSearchParams();
  const requested = params.get("device");
  const [host, setHost] = useState(() => live.some((s) => s.host));
  const [keepAvailable, setKeepAvailable] = useState(false);
  const [rememberAccess, setRememberAccess] = useState(
    () => !live.some((s) => s.host),
  );
  const [selectedPeer, setPeer] = useState<string | null>(
    () => live.find((s) => s.host)?.peer ?? null,
  );
  const [addressOverride, setAddress] = useState<string | null>(null);
  const [selectedDisplay, choose] = useState(() => params.get("display") ?? "");
  // Only infer a viewer target when there is no ambiguity. Sharing always requires
  // an explicit display choice.
  const display =
    selectedDisplay ||
    (!host && displays.status === "ready" && displays.data.length === 1
      ? (displays.data[0]?.id ?? "")
      : "");
  const [internet, setInternet] = useState(false);
  const [relayUrl, setRelayUrl] = useState("");
  const [ticket, setTicket] = useState("");
  const [relayToken, setRelayToken] = useState("");
  const [audioOptions, setAudioOptions] = useState(DEFAULT_AUDIO);
  const [videoProfile, setVideoProfile] = useState<VideoProfile>("automatic");
  const [keyboardMapping, setKeyboardMapping] =
    useState<KeyboardMapping>("physical");
  const info = useAppInfo();
  const [choices, setGrants] = useState(EMPTY_GRANTS);
  const [controlChoice, setControlChoice] = useState<{
    peer: string;
    value: boolean;
  }>();
  function resetPeerSettings() {
    setGrants(EMPTY_GRANTS);
    setKeepAvailable(false);
    setAddress(null);
    setTicket("");
    setRelayToken("");
  }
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
  const viewerControl = info.status === "ready" && canRouteInput(info.data.os);
  const grants = {
    ...choices,
    control: host
      ? choices.control
      : Boolean(
          peer &&
          viewerControl &&
          (controlChoice?.peer === peer
            ? controlChoice.value
            : (readControl(peer) ?? true)),
        ),
  };
  const remote =
    devices.status === "ready"
      ? devices.data.find((device) => device.deviceId === peer)
      : undefined;
  const defaultAddress = host
    ? hostAddress(
        hostStatus.status === "ready" ? (hostStatus.data.address ?? "") : "",
        live.filter((s) => s.host).map((s) => s.listenPort),
      )
    : remote?.internet
      ? ""
      : desktopAddress(remote?.endpoint ?? "");
  const address = addressOverride ?? defaultAddress;
  const needsAddress = Boolean(peer && !defaultAddress);
  const valid =
    trusted.some((device) => device.deviceId === peer) &&
    Boolean(
      (address.trim() || (!host && internet)) &&
      (!internet ||
        (relayUrl.trim().startsWith("https://") &&
          (host || ticket.trim().startsWith("relay1.")))) &&
      displays.status === "ready" &&
      displays.data.some((d) => d.id === display) &&
      !live.some((s) => s.id === `${host ? "host" : "view"}:${display}`) &&
      (!grants.gamepad || !live.some((s) => s.gamepad)) &&
      (!host || live.every((s) => !s.host || s.peer === peer)),
    );
  function permission([key, title, description]: (typeof permissions)[number]) {
    return (
      <label key={key} className="flex items-start gap-4">
        <span className="flex-1">
          {t(title)}
          <span
            id={permissionId + "-" + key}
            className="mt-1 block text-xs text-muted-foreground"
          >
            {t(description)}
          </span>
        </span>
        <Switch
          aria-label={t(title)}
          aria-describedby={permissionId + "-" + key}
          checked={grants[key]}
          disabled={
            (key === "control" && !host && (!viewerControl || !peer)) ||
            (key === "clipboardFiles" &&
              (!grants.clipboard || !grants.files)) ||
            (key === "gamepad" &&
              !grants.gamepad &&
              live.some((s) => s.gamepad))
          }
          onCheckedChange={(v) => {
            if (key === "control" && !host) {
              saveControl(peer, v);
              setControlChoice({ peer, value: v });
              return;
            }
            setGrants({
              ...grants,
              [key]: v,
              ...((key === "clipboard" || key === "files") && !v
                ? { clipboardFiles: false }
                : {}),
              ...(key === "audio" && v ? { microphone: false } : {}),
              ...(key === "microphone" && v ? { audio: false } : {}),
            });
          }}
        />
      </label>
    );
  }
  const additional = permissions.slice(1);
  const enabled = additional
    .filter(([key]) => grants[key])
    .map(([, label]) => t(label));
  return (
    <form
      className="grid items-start gap-4 min-[900px]:grid-cols-2"
      onSubmit={(e) => {
        e.preventDefault();
        if (valid && !busy)
          void run("session_start", {
            request: {
              host,
              keepAvailable:
                host &&
                (keepAvailable || (rememberAccess && !relayToken.trim())),
              address: address.trim() || "0.0.0.0:1",
              peer,
              display,
              internet: internet
                ? {
                    relayUrl: relayUrl.trim(),
                    ticket: ticket.trim(),
                    relayToken: relayToken.trim() || null,
                  }
                : null,
              ...grants,
              audioOptions,
              ...(host ? { videoProfile } : {}),
              ...(!host ? { keyboardMapping } : {}),
              ...(!host && mode.windowed ? { windowed: true } : {}),
            },
            rememberAccess: rememberAccess && !relayToken.trim(),
          });
      }}
    >
      <Card>
        <CardHeader>
          <CardTitle>{t("Start a desktop session")}</CardTitle>
          <CardDescription>
            {t(
              "Choose a previously paired computer. The host must also authorize this session.",
            )}
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-4 text-sm">
          <div className="grid grid-cols-2 gap-1 rounded-lg bg-muted p-1">
            {[false, true].map((value) => (
              <Button
                type="button"
                key={String(value)}
                disabled={live.some((s) => s.host !== value)}
                variant="ghost"
                className="h-auto whitespace-normal aria-pressed:bg-background aria-pressed:text-primary aria-pressed:shadow-sm"
                aria-pressed={host === value}
                onClick={() => {
                  if (host === value) return;
                  setHost(value);
                  choose("");
                  setRememberAccess(!value);
                  resetPeerSettings();
                  setPeer(
                    value ? (live.find((s) => s.host)?.peer ?? "") : null,
                  );
                }}
              >
                {t(value ? "Share this PC" : "View another PC")}
              </Button>
            ))}
          </div>
          <label className="block space-y-1">
            <span>{t("Paired computer")}</span>
            <select
              className="h-9 w-full rounded-md border bg-background px-3 text-sm"
              value={peer}
              onChange={(event) => {
                const id = event.target.value;
                if (id === peer) return;
                setPeer(id);
                resetPeerSettings();
                if (host) setRememberAccess(false);
              }}
            >
              <option value="">{t("Select a trusted computer")}</option>
              {trusted.map((device) => (
                <option key={device.deviceId} value={device.deviceId}>
                  {device.name}
                </option>
              ))}
            </select>
          </label>
          {trusted.length === 0 && (
            <p className="text-xs text-muted-foreground">
              {t("Pair a computer first in")}{" "}
              <Link to="/devices" className="text-primary underline">
                {t("Devices")}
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
          {!host && <ViewerMode mode={mode} />}
          {host && (
            <VideoOptions value={videoProfile} onChange={setVideoProfile} />
          )}
          <div className="space-y-3 border-t pt-4">
            <label className="flex items-start gap-4">
              <span className="flex-1">
                {t(
                  host
                    ? "Remember access on this computer"
                    : "Remember this connection",
                )}
                <span
                  id={permissionId + "-remember"}
                  className="mt-1 block text-xs text-muted-foreground"
                >
                  {t(
                    host
                      ? "Allow this paired computer to reconnect with these permissions whenever Relay runs. Revoke access in Devices."
                      : "Save these settings for one-click reconnection from Devices.",
                  )}
                </span>
              </span>
              <Switch
                aria-label={t(
                  host
                    ? "Remember access on this computer"
                    : "Remember this connection",
                )}
                aria-describedby={permissionId + "-remember"}
                checked={rememberAccess && !relayToken.trim()}
                disabled={Boolean(relayToken.trim())}
                onCheckedChange={setRememberAccess}
              />
            </label>
            {relayToken.trim() && (
              <p className="text-xs text-muted-foreground">
                {t("Connections using a relay access token cannot be saved.")}
              </p>
            )}
            {host && !rememberAccess && (
              <label className="flex items-start gap-4">
                <span className="flex-1">
                  {t("Allow repeat connections")}
                  <span
                    id={permissionId + "-repeat"}
                    className="mt-1 block text-xs text-muted-foreground"
                  >
                    {t(
                      "Keep this display available to the selected paired computer until you stop sharing or close Relay. The permissions below apply to each connection.",
                    )}
                  </span>
                </span>
                <Switch
                  aria-label={t("Allow repeat connections")}
                  aria-describedby={permissionId + "-repeat"}
                  checked={keepAvailable}
                  onCheckedChange={setKeepAvailable}
                />
              </label>
            )}
            {permission(permissions[0])}
            <ConnectionOptions
              title={t("Permissions")}
              icon={SlidersHorizontal}
              hint={enabled.join(" · ") || t("Off")}
            >
              <p className="text-xs text-muted-foreground">
                {t(
                  "Keyboard and mouse preferences are saved per viewer connection. Other permissions reset when you change computers.",
                )}
              </p>
              {!host && grants.control && (
                <KeyboardOptions
                  value={keyboardMapping}
                  onChange={setKeyboardMapping}
                />
              )}
              {additional.map(permission)}
              {(grants.audio || grants.microphone) && (
                <AudioOptionsPanel
                  host={host}
                  microphone={grants.microphone}
                  value={audioOptions}
                  onChange={setAudioOptions}
                />
              )}
            </ConnectionOptions>
            <ConnectionOptions
              title={t("Advanced network settings")}
              icon={Network}
              hint={internet ? t("Internet") : address}
              key={String(needsAddress)}
              defaultOpen={needsAddress}
            >
              <label className="block space-y-1">
                <span>
                  {t(
                    host ? "Local listen address" : "Host IP address and port",
                  )}
                </span>
                <Input
                  value={address}
                  onChange={(e) => setAddress(e.target.value)}
                  placeholder="192.168.1.20:51821"
                />
              </label>
              <p className="text-xs text-muted-foreground">
                {t(
                  host
                    ? "Each shared display needs a distinct listen port and the same paired controller. Clipboard and audio can each be enabled on one display."
                    : "Use the listen port shown on the host for the selected display. Edit the address for a reachable LAN or VPN connection.",
                )}
              </p>
              <div className="space-y-3 border-t pt-4">
                <label className="flex items-center justify-between gap-3">
                  <span>{t("Use self-hosted internet connectivity")}</span>
                  <Switch
                    aria-label={t("Use self-hosted internet connectivity")}
                    checked={internet}
                    onCheckedChange={setInternet}
                  />
                </label>
                {internet && (
                  <>
                    <label className="block space-y-1">
                      <span>{t("Self-hosted relay URL")}</span>
                      <Input
                        value={relayUrl}
                        onChange={(e) => setRelayUrl(e.target.value)}
                        placeholder="https://relay.example.com"
                      />
                    </label>
                    <label className="block space-y-1">
                      <span>{t("Relay access token (if required)")}</span>
                      <Input
                        type="password"
                        autoComplete="off"
                        value={relayToken}
                        onChange={(e) => setRelayToken(e.target.value)}
                      />
                    </label>
                    {!host && (
                      <label className="block space-y-1">
                        <span>{t("Host connection ticket")}</span>
                        <Input
                          value={ticket}
                          onChange={(e) => setTicket(e.target.value)}
                          placeholder="relay1.…"
                        />
                      </label>
                    )}
                    <p className="text-xs text-muted-foreground">
                      {t(
                        "A reachable direct address is tried first. Share the host ticket through a trusted channel. Both devices must be paired.",
                      )}
                    </p>
                  </>
                )}
              </div>
            </ConnectionOptions>
          </div>
        </CardContent>
      </Card>
      <Card>
        <CardHeader>
          <CardTitle>
            {t(host ? "Display to share" : "Assign a local display")}
          </CardTitle>
          <CardDescription>
            {t(
              host
                ? "Only the selected display is streamed."
                : mode.windowed
                  ? "Window"
                  : "The session fills the selected physical monitor.",
            )}
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          {displays.status === "ready" ? (
            <DisplayLayout
              displays={displays.data}
              selected={display}
              onSelect={choose}
              assigned={live
                .filter((s) => s.host === host)
                .map((s) => s.id.slice(5))}
              disabled={live
                .filter((s) => s.host === host)
                .map((s) => s.id.slice(5))}
            />
          ) : (
            <p>
              {displays.status === "loading"
                ? t("Reading layout…")
                : displays.message}
            </p>
          )}
          {displays.status === "ready" &&
            displays.data.map((d, i) => (
              <p
                key={d.id}
                className="flex items-center gap-2 text-xs text-muted-foreground"
              >
                <Monitor className="size-4" aria-hidden />
                {i + 1} · {d.label}
                <span className="ml-auto">
                  {d.width} × {d.height}
                </span>
              </p>
            ))}
          <p className="text-xs leading-relaxed text-muted-foreground">
            {t(
              "Both sides must enable each permission. With keyboard and mouse control enabled, press Ctrl + Alt + Shift + F12 to end the session. Use only with a trusted computer.",
            )}
          </p>
          <Button type="submit" disabled={!valid || busy} className="w-full">
            <ShieldCheck />
            {t(
              host
                ? "Allow this peer to view my screen"
                : "Connect to verified host",
            )}
          </Button>
        </CardContent>
      </Card>
    </form>
  );
}
export function RemoteDesktopPage() {
  const { t } = useLocale();
  const [params] = useSearchParams();
  const { session, sessions, live, selectSession, error, run, busy } =
    useSession();
  const devices = useDevices();
  return (
    <div>
      <PageHeader
        title="Remote Desktop"
        description="Encrypted desktop sessions over QUIC and TLS 1.3."
      />
      <div className="space-y-4 p-4 lg:p-6">
        {error && (
          <p role="alert" className="text-sm text-destructive">
            {error}
          </p>
        )}
        {sessions.map((s) => (
          <Card key={s.id}>
            <CardHeader>
              <CardTitle>
                {t(s.host ? "Sharing" : "Viewing")} · {s.display}
              </CardTitle>
              <CardDescription>
                {!s.host &&
                  s.phase === "connected" &&
                  t(s.windowed ? "Window" : "Full monitor") + " · "}
                {s.detail}
              </CardDescription>
            </CardHeader>
            <CardContent className="space-y-4 text-sm">
              {s.phase !== "error" && (
                <div className="flex flex-wrap gap-2">
                  <Button
                    variant="outline"
                    disabled={session?.id === s.id}
                    onClick={() => selectSession(s.id)}
                  >
                    {t("Select session")}
                  </Button>
                  <Button
                    variant="destructive"
                    disabled={busy}
                    onClick={() => void run("session_stop", { id: s.id })}
                  >
                    {t(
                      s.host ? "Stop sharing and revoke access" : "Disconnect",
                    )}
                  </Button>
                  {s.host && (
                    <Button
                      variant="outline"
                      disabled={busy}
                      onClick={() =>
                        void run("session_stop", {
                          id: s.id,
                          forgetAccess: false,
                        })
                      }
                    >
                      {t("Pause sharing")}
                    </Button>
                  )}
                </div>
              )}
              {!s.host &&
                s.remotePort &&
                devices.status === "ready" &&
                (() => {
                  const device = devices.data.find(
                    (d) => d.deviceId === s.peer && !d.internet,
                  );
                  return device?.endpoint ? (
                    <ScreenSwitcher
                      key={`${s.id}:${s.remotePort}`}
                      peer={s.peer}
                      address={device.endpoint}
                      sessionId={s.id}
                      port={s.remotePort}
                      windowed={s.windowed}
                    />
                  ) : null;
                })()}
              <p className="font-mono text-xs">{relayId(s.peer)}</p>
              {s.internetTicket && (
                <label className="block space-y-1">
                  <span>{t("Connection ticket · select to copy")}</span>
                  <Input
                    readOnly
                    value={s.internetTicket}
                    onFocus={(event) => event.target.select()}
                  />
                </label>
              )}
              {s.path && (
                <p className="text-xs text-muted-foreground">
                  {t("Path")} · {t(s.path.kind)}
                  {s.path.rttMs !== null && ` · ${s.path.rttMs} ms RTT`}
                  {s.path.kind === "relay" &&
                    ` · ↑ ${Math.round(s.path.uploadBytesPerSecond / 1024)} KiB/s · ↓ ${Math.round(s.path.downloadBytesPerSecond / 1024)} KiB/s`}
                </p>
              )}
              {s.host && s.listenPort && (
                <p className="text-xs text-muted-foreground">
                  {t("Listen port")} · {s.listenPort}
                </p>
              )}
              {s.phase === "connected" && (
                <>
                  <p>
                    {s.videoFps != null && (
                      <span className="mr-3 font-medium tabular-nums">
                        {s.videoFps} FPS
                      </span>
                    )}
                    {s.frames} {t(s.host ? "frames sent" : "frames presented")}
                  </p>
                  {s.audioError && (
                    <p role="alert" className="text-sm text-destructive">
                      {t("Audio unavailable")} · {s.audioError}
                    </p>
                  )}
                  <ConnectionOptions
                    title={t("Session details")}
                    icon={Activity}
                    hint={permissions
                      .filter(([key]) => s[key])
                      .map(([, label]) => t(label))
                      .join(" · ")}
                  >
                    {(s.encodeMs != null ||
                      s.decodeMs != null ||
                      s.presentMs != null) && (
                      <div className="flex flex-wrap gap-x-3 gap-y-1 text-xs tabular-nums text-muted-foreground">
                        {s.captureTargetFps != null && (
                          <span>
                            {t("Capture target")} · {s.captureTargetFps} FPS
                          </span>
                        )}
                        {s.encodeMs != null && (
                          <span>
                            {t("Encode")} · {s.encodeMs.toFixed(1)} ms
                          </span>
                        )}
                        {s.decodeMs != null && (
                          <span>
                            {t("Decode")} · {s.decodeMs.toFixed(1)} ms
                          </span>
                        )}
                        {s.presentMs != null && (
                          <span>
                            {t("Render submission")} · {s.presentMs.toFixed(1)}{" "}
                            ms
                          </span>
                        )}
                      </div>
                    )}
                    {s.videoBitrate && (
                      <p className="text-xs text-muted-foreground">
                        {t("Video target")} ·{" "}
                        {(s.videoBitrate / 1_000_000).toFixed(2)} Mbps
                      </p>
                    )}
                    {s.audioBitrate && (
                      <p className="text-xs text-muted-foreground">
                        {t("Audio")} · {Math.round(s.audioBitrate / 1000)} kbps
                        {s.audioBufferMs
                          ? ` · ${s.audioBufferMs} ms ${t("buffer")}`
                          : ""}
                        {s.audioPlayoutMs
                          ? ` · ${s.audioPlayoutMs} ms ${t("receiver delay")}`
                          : ""}
                      </p>
                    )}
                    {s.microphoneBitrate && (
                      <p className="text-xs text-muted-foreground">
                        {t("Microphone")} ·{" "}
                        {Math.round(s.microphoneBitrate / 1000)} kbps
                        {s.audioBufferMs
                          ? ` · ${s.audioBufferMs} ms ${t("buffer")}`
                          : ""}
                      </p>
                    )}
                    <ul className="grid gap-x-5 gap-y-1 rounded-lg border p-3 text-xs sm:grid-cols-2 xl:grid-cols-3">
                      {permissions.map(([key, title]) => (
                        <li
                          key={key}
                          className="flex items-center justify-between gap-2 py-1"
                        >
                          <span>{t(title)}</span>
                          <span
                            className={
                              s[key]
                                ? "font-medium text-primary"
                                : "text-muted-foreground"
                            }
                          >
                            {t(s[key] ? "Enabled" : "Off")}
                          </span>
                        </li>
                      ))}
                    </ul>
                  </ConnectionOptions>
                </>
              )}
              {s.control && (
                <p>
                  {t(
                    "With keyboard and mouse control enabled, press Ctrl + Alt + Shift + F12 to end the session.",
                  )}
                </p>
              )}
              {s.phase === "error" && (
                <p role="alert" className="text-destructive">
                  {s.detail}
                </p>
              )}
            </CardContent>
          </Card>
        ))}
        {session ? (
          live.length > 0 && !params.has("device") && !params.has("display") ? (
            <ConnectionOptions
              title={t("Start a desktop session")}
              icon={Plus}
              unmountOnClose
            >
              <PairForm devices={devices} key={params.toString()} />
            </ConnectionOptions>
          ) : (
            <PairForm devices={devices} key={params.toString()} />
          )
        ) : !session && !error ? (
          t("Loading…")
        ) : null}
      </div>
    </div>
  );
}
