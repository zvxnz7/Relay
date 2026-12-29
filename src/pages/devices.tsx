import { usePairAndConnect } from "@/hooks/use-pair-and-connect";
import { ViewerMode } from "@/components/viewer-mode";
import { Localized } from "@/components/localized";
import { ConfirmAction } from "@/components/confirm-action";
import { useLocale } from "@/hooks/use-locale";
import { useState } from "react";
import { useQuickConnect } from "@/hooks/use-quick-connect";
import { ConnectionOptions } from "@/components/connection-options";
import { Link, useSearchParams } from "react-router-dom";
import {
  Computer,
  Settings2,
  Ellipsis,
  Monitor,
  Mail,
  Plus,
  Copy,
  Link2,
  Radio,
  ShieldCheck,
  Unplug,
} from "lucide-react";
import { toast } from "sonner";
import { PageHeader } from "@/components/layout/page-header";
import { SavedConnections } from "@/components/saved-connections";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { useDevices } from "@/hooks/use-devices";
import { useHost } from "@/hooks/use-host";
import { DeviceActions } from "@/components/device-actions";
import { relayId, validRelayId } from "@/lib/device-id";
import {
  addDevice,
  addInternetDevice,
  createPairingInvitation,
  errorMessage,
  pairByDeviceId,
  pairWithInvitation,
  revokePairingInvitation,
  revokeController,
  enableUnattended,
  disableUnattended,
  startHost,
  stopHost,
} from "@/lib/tauri";

/** Pairing and hosting are always initiated by the local user. */
export function DevicesPage() {
  const { t, locale } = useLocale();
  const devices = useDevices();

  const host = useHost();
  const [address, setAddress] = useState("");
  const [bind, setBind] = useState("");
  const [relayUrl, setRelayUrl] = useState("");
  const [ticket, setTicket] = useState("");
  const [hostRelay, setHostRelay] = useState("");
  const [relayToken, setRelayToken] = useState("");
  const [hostToken, setHostToken] = useState("");
  const [invitation, setInvitation] = useState("");
  const [invitationAddress, setInvitationAddress] = useState("");
  const [deviceId, setDeviceId] = useState("");
  const [deviceAddress, setDeviceAddress] = useState("");
  const [issued, setIssued] = useState<[string, number] | null>(null);
  const [adding, setAdding] = useState(false);

  const [params, setParams] = useSearchParams();
  const showSetup = params.get("add") === "1";
  const [method, setMethod] = useState("Relay ID");
  const [expanded, setExpanded] = useState("");
  function setSetup(open: boolean) {
    const next = new URLSearchParams(params);
    if (open) next.set("add", "1");
    else next.delete("add");
    setParams(next, { replace: true });
  }
  const { connecting, failure, connect, mode } = useQuickConnect(adding);
  const { waiting, stopWaiting, pairAndConnect } = usePairAndConnect(connect);
  const addingOrConnecting = adding || Boolean(connecting || waiting);
  async function add() {
    if (!address.trim() || addingOrConnecting) return;
    setAdding(true);
    try {
      await addDevice(address.trim());
      setAddress("");
      setSetup(false);
      devices.refresh();
      toast.success(t("Address added"));
    } catch (error) {
      toast.error(t("Could not reach device"), {
        description: errorMessage(error),
      });
    } finally {
      setAdding(false);
    }
  }

  async function addInternet() {
    if (addingOrConnecting || !relayUrl.trim() || !ticket.trim()) return;
    setAdding(true);
    try {
      await addInternetDevice(
        relayUrl.trim(),
        ticket.trim(),
        relayToken.trim(),
      );
      setTicket("");
      setRelayToken("");
      setSetup(false);
      devices.refresh();
      toast.success(t("Internet device added"));
    } catch (error) {
      toast.error(t("Could not reach device"), {
        description: errorMessage(error),
      });
    } finally {
      setAdding(false);
    }
  }

  async function redeem() {
    if (addingOrConnecting || !invitation.trim()) return;
    setAdding(true);
    try {
      await pairWithInvitation(
        invitation.trim(),
        invitationAddress.trim() || undefined,
      );
      setInvitation("");
      setInvitationAddress("");
      setSetup(false);
      devices.refresh();
      toast.success(t("Computer paired"));
    } catch (error) {
      toast.error(t("Could not pair"), { description: errorMessage(error) });
    } finally {
      setAdding(false);
    }
  }

  async function pairById() {
    if (addingOrConnecting || !validRelayId(deviceId)) return;
    setAdding(true);
    try {
      await pairByDeviceId(deviceId.trim(), deviceAddress.trim() || undefined);
      setDeviceId("");
      setDeviceAddress("");
      setSetup(false);
      devices.refresh();
      toast.success(
        t("Pairing started. Confirm matching codes on both computers."),
      );
    } catch (error) {
      toast.error(t("Could not pair"), { description: errorMessage(error) });
    } finally {
      setAdding(false);
    }
  }

  async function issue() {
    try {
      if (host.status !== "ready") return;
      if (!host.data.active) {
        if (hostRelay.trim() && !hostRelay.trim().startsWith("https://")) {
          toast.error(t("Enter a valid HTTPS relay URL first"));
          return;
        }
        const started = await host.run(() =>
          startHost(
            bind.trim() || undefined,
            hostRelay.trim() || undefined,
            hostToken.trim() || undefined,
          ),
        );
        if (!started) return;
      }
      setIssued(await createPairingInvitation());
    } catch (error) {
      toast.error(t("Could not create invitation"), {
        description: errorMessage(error),
      });
    }
  }

  async function revokeInvite() {
    try {
      await revokePairingInvitation();
      setIssued(null);
      toast.success(t("Invitation revoked"));
    } catch (error) {
      toast.error(t("Could not revoke invitation"), {
        description: errorMessage(error),
      });
    }
  }

  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Devices"
        actions={
          <Button
            variant={showSetup ? "outline" : "default"}
            size="sm"
            aria-expanded={showSetup}
            aria-controls="device-setup"
            onClick={() => setSetup(!showSetup)}
          >
            {!showSetup && <Plus aria-hidden />}
            {t(showSetup ? "Hide setup" : "Add a computer")}
          </Button>
        }
      />
      <div className="mx-auto w-full max-w-7xl p-5">
        <div id="device-setup" hidden={!showSetup} className="mb-4">
          <Card size="sm">
            <CardContent className="space-y-3 text-sm">
              <div
                className="flex flex-wrap gap-1"
                role="group"
                aria-label={t("Connection method")}
              >
                {["Relay ID", "IP address", "Invitation", "Internet"].map(
                  (item) => (
                    <Button
                      key={item}
                      size="sm"
                      variant={method === item ? "secondary" : "ghost"}
                      aria-pressed={method === item}
                      onClick={() => setMethod(item)}
                    >
                      {t(item)}
                    </Button>
                  ),
                )}
              </div>
              {method === "Relay ID" && (
                <form
                  aria-label={t("Pair using a device ID")}
                  className="grid items-end gap-3 md:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto]"
                  onSubmit={(event) => {
                    event.preventDefault();
                    void pairById();
                  }}
                >
                  <p className="text-xs text-muted-foreground md:col-span-3">
                    {t(
                      "Enter the host's short Relay ID. Compare the security code once when pairing. Nearby hosts are found automatically.",
                    )}
                  </p>
                  <label className="block space-y-1">
                    <span>{t("Host device ID")}</span>
                    <Input
                      placeholder="123 456 789"
                      autoCapitalize="characters"
                      autoComplete="off"
                      value={deviceId}
                      onChange={(event) => setDeviceId(event.target.value)}
                    />
                  </label>
                  <label className="block space-y-1">
                    <span>{t("Optional host IP and port")}</span>
                    <Input
                      placeholder="192.168.1.20:51820"
                      value={deviceAddress}
                      onChange={(event) => setDeviceAddress(event.target.value)}
                    />
                  </label>
                  <Button
                    type="submit"
                    disabled={addingOrConnecting || !validRelayId(deviceId)}
                  >
                    <ShieldCheck /> {t("Pair by device ID")}
                  </Button>
                </form>
              )}
              {method === "Invitation" && (
                <form
                  aria-label={t("Pair with an invitation")}
                  className="grid items-end gap-3 md:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto]"
                  onSubmit={(event) => {
                    event.preventDefault();
                    void redeem();
                  }}
                >
                  <p className="text-xs text-muted-foreground md:col-span-3">
                    <Localized
                      text={
                        "Paste an invitation created on the host. Invitations expire after 24 hours. Pairing stays saved until you forget or revoke the device."
                      }
                    />
                  </p>
                  <label className="block space-y-1 text-sm">
                    <span>{t("Pairing invitation")}</span>
                    <Input
                      placeholder="relay-invite1.…"
                      type="password"
                      autoComplete="off"
                      value={invitation}
                      onChange={(event) => setInvitation(event.target.value)}
                    />
                  </label>
                  <label className="block space-y-1 text-sm">
                    <span>{t("Optional host IP and port")}</span>
                    <Input
                      placeholder={t("Host IP:port if not discovered")}
                      value={invitationAddress}
                      onChange={(event) =>
                        setInvitationAddress(event.target.value)
                      }
                    />
                  </label>
                  <Button
                    type="submit"
                    disabled={addingOrConnecting || !invitation.trim()}
                  >
                    <ShieldCheck /> <Localized text={"Pair computer"} />
                  </Button>
                </form>
              )}
              {method === "IP address" && (
                <form
                  aria-label={t("Add by IP address")}
                  className="flex items-end gap-2"
                  onSubmit={(event) => {
                    event.preventDefault();
                    void add();
                  }}
                >
                  <label className="min-w-0 flex-1 space-y-1 text-sm">
                    <span>{t("Device IP and port")}</span>
                    <Input
                      placeholder="192.168.1.20:51820"
                      value={address}
                      onChange={(event) => setAddress(event.target.value)}
                    />
                  </label>
                  <Button
                    type="submit"
                    variant="outline"
                    disabled={addingOrConnecting || !address.trim()}
                  >
                    <Link2 />
                    {adding ? (
                      <Localized text={"Adding…"} />
                    ) : (
                      <Localized text={"Add"} />
                    )}
                  </Button>
                </form>
              )}
              {method === "Internet" && (
                <form
                  className="grid items-end gap-3 text-sm sm:grid-cols-2"
                  onSubmit={(event) => {
                    event.preventDefault();
                    void addInternet();
                  }}
                >
                  <label className="block space-y-1">
                    <span>
                      <Localized text={"Self-hosted relay URL"} />
                    </span>
                    <Input
                      value={relayUrl}
                      onChange={(e) => setRelayUrl(e.target.value)}
                      placeholder="https://relay.example.com"
                    />
                  </label>
                  <label className="block space-y-1">
                    <span>
                      <Localized text={"Relay access token (if required)"} />
                    </span>
                    <Input
                      type="password"
                      autoComplete="off"
                      value={relayToken}
                      onChange={(e) => setRelayToken(e.target.value)}
                    />
                  </label>
                  <label className="block space-y-1">
                    <span>
                      <Localized text={"Host pairing ticket"} />
                    </span>
                    <Input
                      value={ticket}
                      onChange={(e) => setTicket(e.target.value)}
                      placeholder="relay1.…"
                    />
                  </label>
                  <Button
                    variant="outline"
                    disabled={
                      addingOrConnecting ||
                      !relayUrl.trim().startsWith("https://") ||
                      !ticket.trim().startsWith("relay1.")
                    }
                    type="submit"
                  >
                    <Localized text={"Add internet device"} />
                  </Button>
                </form>
              )}
            </CardContent>
          </Card>
        </div>
        <div className="grid items-start gap-4 lg:grid-cols-[minmax(0,1fr)_minmax(18rem,32%)]">
          <div className="min-w-0 space-y-4">
            <Card>
              <CardHeader>
                <CardTitle
                  role="heading"
                  aria-level={2}
                  className="flex items-center gap-2"
                >
                  <Computer className="size-4" />{" "}
                  <Localized text={"Computers"} />
                </CardTitle>
                {host.status === "ready" &&
                  host.data.controllerDiscoveryError && (
                    <p role="status" className="text-xs text-muted-foreground">
                      {t(
                        "Automatic discovery is unavailable. Add the device by IP.",
                      )}
                    </p>
                  )}
              </CardHeader>
              <CardContent className="space-y-4">
                {devices.status === "ready" &&
                  devices.data.some(
                    (d) => d.trusted && !d.internet && d.endpoint,
                  ) && <ViewerMode mode={mode} compact />}
                {waiting && (
                  <div className="flex items-center justify-between gap-2">
                    <p role="status">
                      {t("Waiting for the host to share a screen…")}
                    </p>
                    <Button
                      variant="outline"
                      size="sm"
                      onClick={() => stopWaiting()}
                    >
                      {t("Stop waiting")}
                    </Button>
                  </div>
                )}
                {devices.status === "loading" && (
                  <p role="status" className="text-sm text-muted-foreground">
                    <Localized text={"Looking for devices…"} />
                  </p>
                )}
                {devices.status === "error" && (
                  <p role="alert" className="text-sm text-destructive">
                    {devices.message}{" "}
                    <Button
                      size="sm"
                      variant="outline"
                      onClick={devices.refresh}
                    >
                      {t("Retry")}
                    </Button>
                  </p>
                )}
                {devices.status === "ready" && devices.data.length === 0 && (
                  <div className="rounded-lg border border-dashed p-5 text-sm text-muted-foreground">
                    <Radio className="mb-2 size-5" />
                    <p className="font-medium text-foreground">
                      <Localized text={"No computers found"} />
                    </p>
                    <p className="mt-1">
                      {t(
                        "Nearby devices appear automatically. Add an IP address for a VPN or another network.",
                      )}
                    </p>
                  </div>
                )}
                {devices.status === "ready" &&
                  [...devices.data]
                    .sort((a, b) => Number(b.trusted) - Number(a.trusted))
                    .map((device) => (
                      <div
                        key={device.deviceId}
                        role="group"
                        aria-label={device.name}
                        className="space-y-2 border-t pt-3"
                      >
                        <div className="flex flex-wrap items-center gap-3">
                          <div className="flex size-10 shrink-0 items-center justify-center rounded-lg bg-primary/10 text-primary">
                            <Monitor aria-hidden className="size-5" />
                          </div>
                          <div className="min-w-28 flex-1">
                            <p
                              className="truncate font-medium"
                              title={device.name}
                            >
                              {device.name}
                            </p>
                            <p className="truncate text-xs text-muted-foreground">
                              {device.os} · {relayId(device.deviceId)}
                            </p>
                          </div>
                          <Badge
                            variant={device.trusted ? "secondary" : "outline"}
                          >
                            {t(device.trusted ? device.state : "Unpaired")}
                          </Badge>
                          {device.pairingCode && (
                            <div className="space-y-2 rounded-md bg-muted p-3">
                              <p className="text-sm">
                                <Localized
                                  text={
                                    "Compare this code with the host before confirming."
                                  }
                                />
                              </p>
                              <p className="font-mono text-xl font-semibold">
                                {device.pairingCode}
                              </p>
                            </div>
                          )}
                          {device.pairingCode ? (
                            <>
                              {!device.internet && (
                                <Button
                                  size="sm"
                                  disabled={addingOrConnecting}
                                  onClick={() =>
                                    void pairAndConnect(
                                      device.deviceId,
                                      device.pairingCode!,
                                    )
                                  }
                                >
                                  {t("Codes match · Connect")}
                                </Button>
                              )}
                              <Button
                                size="sm"
                                disabled={addingOrConnecting}
                                variant="outline"
                                onClick={() =>
                                  void devices.actions.confirmPairing(
                                    device.deviceId,
                                  )
                                }
                              >
                                <Localized text={"Codes match"} />
                              </Button>
                              <Button
                                size="sm"
                                variant="outline"
                                onClick={() => {
                                  if (waiting === device.deviceId)
                                    stopWaiting();
                                  void devices.actions.cancelPairing(
                                    device.deviceId,
                                  );
                                }}
                              >
                                <Localized text={"Cancel"} />
                              </Button>
                            </>
                          ) : device.state === "pairing" ||
                            device.state === "connecting" ? (
                            <span className="text-sm text-muted-foreground">
                              <Localized text={"Connecting…"} />
                            </span>
                          ) : device.trusted ? (
                            <>
                              {failure?.peer === device.deviceId && (
                                <p
                                  role="alert"
                                  className="w-full break-words text-sm text-destructive"
                                >
                                  {failure.message}
                                </p>
                              )}
                              {device.endpoint && !device.internet && (
                                <Button
                                  size="sm"
                                  disabled={addingOrConnecting}
                                  onClick={() =>
                                    void connect(
                                      device.deviceId,
                                      device.endpoint!,
                                    )
                                  }
                                >
                                  {t(
                                    connecting === device.deviceId
                                      ? "Connecting…"
                                      : failure?.peer === device.deviceId
                                        ? "Retry"
                                        : "Connect",
                                  )}
                                </Button>
                              )}
                              {(!device.endpoint || device.internet) && (
                                <Button size="sm" variant="outline" asChild>
                                  <Link
                                    to={`/remote-desktop?device=${device.deviceId}`}
                                  >
                                    {t("Advanced desktop options")}
                                  </Link>
                                </Button>
                              )}
                              <Button
                                size="icon-sm"
                                variant="ghost"
                                aria-label={t("Device options")}
                                title={t("Device options")}
                                aria-expanded={expanded === device.deviceId}
                                aria-controls={"options-" + device.deviceId}
                                onClick={() =>
                                  setExpanded(
                                    expanded === device.deviceId
                                      ? ""
                                      : device.deviceId,
                                  )
                                }
                              >
                                <Ellipsis aria-hidden />
                              </Button>
                            </>
                          ) : (
                            <Button
                              size="sm"
                              onClick={() =>
                                void devices.actions.pair(device.deviceId)
                              }
                            >
                              <ShieldCheck />
                              <Localized text={"Pair"} />
                            </Button>
                          )}
                        </div>
                        {device.detail &&
                          (device.state === "failed" ||
                            !device.trusted ||
                            expanded === device.deviceId) && (
                            <p className="break-words text-xs text-muted-foreground">
                              {device.detail}
                            </p>
                          )}
                        {device.trusted && (
                          <div
                            id={"options-" + device.deviceId}
                            hidden={expanded !== device.deviceId}
                            className="space-y-3 rounded-lg bg-muted/40 p-3"
                          >
                            <div className="flex flex-wrap items-center gap-2">
                              <span className="mr-auto text-xs text-muted-foreground">
                                {device.internet
                                  ? t("Self-hosted tunnel")
                                  : device.endpoint}
                              </span>
                              {device.endpoint && !device.internet && (
                                <Button size="sm" variant="outline" asChild>
                                  <Link
                                    to={`/remote-desktop?device=${device.deviceId}`}
                                  >
                                    <Localized
                                      text={"Advanced desktop options"}
                                    />
                                  </Link>
                                </Button>
                              )}
                              <ConfirmAction
                                trigger="Forget"
                                title="Forget this computer?"
                                description="This removes the saved pairing for this computer."
                                confirm="Confirm forget"
                                subject={device.name}
                                onConfirm={() =>
                                  void devices.actions.forget(device.deviceId)
                                }
                              />
                            </div>
                            <DeviceActions
                              id={device.deviceId}
                              name={device.name}
                              endpoint={device.endpoint}
                            />
                          </div>
                        )}
                      </div>
                    ))}
              </CardContent>
            </Card>
            <SavedConnections />
          </div>
          <Card size="sm">
            <CardHeader>
              <CardTitle
                role="heading"
                aria-level={2}
                className="flex items-center gap-2"
              >
                <Radio className="size-4" />{" "}
                <Localized text={"Host this computer"} />
              </CardTitle>
              <CardDescription>
                <Localized
                  text={
                    "Nearby computers can request access while Relay is open. Check the code before accepting."
                  }
                />
              </CardDescription>
            </CardHeader>
            <CardContent className="space-y-4 text-sm">
              {host.status === "loading" && (
                <p role="status">
                  <Localized text={"Loading host status…"} />
                </p>
              )}
              {host.status === "error" && (
                <p role="alert" className="text-destructive">
                  {host.message}
                </p>
              )}
              {host.status === "ready" && (
                <>
                  <div className="flex items-center justify-between gap-2">
                    <Badge variant={host.data.active ? "secondary" : "outline"}>
                      {t(host.data.active ? "Pairing active" : "Stopped")}
                    </Badge>
                    {host.data.address && (
                      <span className="break-all font-mono text-xs text-muted-foreground">
                        {host.data.address}
                      </span>
                    )}
                  </div>
                  <div className="space-y-1 text-sm">
                    <label htmlFor="host-relay-id">{t("Relay ID")}</label>
                    <div className="flex gap-2">
                      <Input
                        id="host-relay-id"
                        readOnly
                        className="font-mono"
                        value={relayId(host.data.fingerprint)}
                        onFocus={(event) => event.target.select()}
                      />
                      <Button
                        type="button"
                        variant="outline"
                        onClick={() =>
                          void (async () => {
                            try {
                              await navigator.clipboard.writeText(
                                relayId(host.data.fingerprint),
                              );
                              toast.success(t("Relay ID copied"));
                            } catch {
                              toast.error(
                                t(
                                  "Clipboard unavailable. Select and copy the ID.",
                                ),
                              );
                            }
                          })()
                        }
                      >
                        <Copy /> {t("Copy")}
                      </Button>
                    </div>
                  </div>
                  <details className="text-xs text-muted-foreground">
                    <summary className="cursor-pointer">
                      {t("Full security fingerprint")}
                    </summary>
                    <Input
                      readOnly
                      value={host.data.fingerprint}
                      className="mt-2 font-mono"
                      onFocus={(event) => event.target.select()}
                    />
                  </details>
                  {host.data.discoveryError && (
                    <p className="text-xs text-muted-foreground">
                      <Localized
                        text={"Discovery unavailable. Connect by IP."}
                      />{" "}
                      {host.data.discoveryError}
                    </p>
                  )}
                  {host.data.hostError && (
                    <p role="alert" className="text-sm text-destructive">
                      <Localized
                        text={"Host recovery failed and will retry."}
                      />{" "}
                      {host.data.hostError}
                    </p>
                  )}
                  {host.data.internetTicket && (
                    <label className="block space-y-1">
                      <span>{t("Pairing ticket · select to copy")}</span>
                      <Input
                        readOnly
                        value={host.data.internetTicket}
                        onFocus={(event) => event.target.select()}
                      />
                    </label>
                  )}
                  {host.data.hostError && (
                    <Button
                      variant="outline"
                      onClick={() => void host.run(stopHost)}
                    >
                      <Localized text={"Cancel host recovery"} />
                    </Button>
                  )}
                  {host.data.active ? (
                    <ConnectionOptions
                      title={t("Advanced network settings")}
                      icon={Settings2}
                    >
                      <Button
                        variant="outline"
                        onClick={() => void host.run(stopHost)}
                      >
                        <Unplug />
                        <Localized text={"Stop pairing service"} />
                      </Button>
                    </ConnectionOptions>
                  ) : (
                    <>
                      <ConnectionOptions
                        title={t("Advanced network settings")}
                        icon={Settings2}
                      >
                        <label className="block space-y-1 text-sm">
                          <span>{t("Host listen address")}</span>
                          <Input
                            placeholder={t("0.0.0.0:51820 (default)")}
                            value={bind}
                            onChange={(event) => setBind(event.target.value)}
                          />
                        </label>
                        <label className="block space-y-1">
                          <span>
                            <Localized
                              text={"Self-hosted relay URL (optional)"}
                            />
                          </span>
                          <Input
                            value={hostRelay}
                            onChange={(e) => setHostRelay(e.target.value)}
                            placeholder="https://relay.example.com"
                          />
                        </label>
                        {hostRelay && (
                          <label className="block space-y-1">
                            <span>
                              <Localized
                                text={"Relay access token (if required)"}
                              />
                            </span>
                            <Input
                              type="password"
                              autoComplete="off"
                              value={hostToken}
                              onChange={(e) => setHostToken(e.target.value)}
                            />
                          </label>
                        )}
                      </ConnectionOptions>
                      <Button
                        disabled={Boolean(
                          hostRelay.trim() &&
                          !hostRelay.trim().startsWith("https://"),
                        )}
                        onClick={() =>
                          void host.run(() =>
                            startHost(
                              bind.trim() || undefined,
                              hostRelay.trim() || undefined,
                              hostToken.trim() || undefined,
                            ),
                          )
                        }
                      >
                        <Radio />
                        <Localized text={"Start pairing service"} />
                      </Button>
                    </>
                  )}
                  <ConnectionOptions
                    title={t("Pairing invitation")}
                    icon={Mail}
                  >
                    <p className="text-xs text-muted-foreground">
                      {t(
                        "Create a one-use invitation valid for 24 hours. This starts the pairing service if needed. Share it privately with the controller. Creating another revokes the previous one.",
                      )}
                    </p>
                    {issued && (
                      <>
                        <Input
                          aria-label={t("Generated pairing invitation")}
                          readOnly
                          value={issued[0]}
                          onFocus={(event) => event.target.select()}
                        />
                        <p className="text-xs text-muted-foreground">
                          <Localized text={"Expires"} />{" "}
                          {new Date(issued[1]).toLocaleString(locale)}
                        </p>
                      </>
                    )}
                    <div className="flex flex-wrap gap-2">
                      <Button
                        type="button"
                        variant="outline"
                        onClick={() => void issue()}
                      >
                        {t(issued ? "Replace invitation" : "Create invitation")}
                      </Button>
                      <Button
                        type="button"
                        variant="ghost"
                        onClick={() => void revokeInvite()}
                      >
                        <Localized text={"Revoke invitation"} />
                      </Button>
                    </div>
                  </ConnectionOptions>
                  {host.data.trusted.length > 0 && (
                    <p className="font-medium">
                      <Localized text={"Trusted controllers"} />
                    </p>
                  )}
                  {host.data.trusted.map((device) => (
                    <div
                      key={device.deviceId}
                      role="group"
                      aria-label={device.name}
                      className="space-y-2 rounded-md border p-3"
                    >
                      <p>
                        {device.name} · {device.os}
                      </p>
                      <p className="break-all font-mono text-xs text-muted-foreground">
                        {relayId(device.deviceId)}
                      </p>
                      <div className="flex flex-wrap gap-2">
                        {device.unattended ? (
                          <ConfirmAction
                            trigger="Disable unattended access"
                            title="Disable unattended access?"
                            description="Stop sharing all screens with this controller. Pairing will remain saved."
                            confirm="Disable access"
                            subject={device.name}
                            onConfirm={() =>
                              void host.run(() =>
                                disableUnattended(device.deviceId),
                              )
                            }
                          />
                        ) : (
                          <ConfirmAction
                            trigger="Enable unattended access"
                            title="Allow unattended access?"
                            description="This controller can view and control all current screens, sync the clipboard and transfer files whenever Relay runs. You can revoke access here."
                            confirm="Allow access"
                            subject={device.name}
                            disabled={!host.data.active}
                            onConfirm={() =>
                              void host.run(() =>
                                enableUnattended(device.deviceId),
                              )
                            }
                          />
                        )}
                        <ConfirmAction
                          trigger="Revoke"
                          title="Revoke this controller?"
                          description="This controller will lose access to this computer."
                          confirm="Confirm revoke"
                          subject={device.name}
                          onConfirm={() =>
                            void host.run(() =>
                              revokeController(device.deviceId),
                            )
                          }
                        />
                      </div>
                    </div>
                  ))}
                </>
              )}
            </CardContent>
          </Card>
        </div>
      </div>
    </div>
  );
}
