import { Localized } from "@/components/localized";
import { useState } from "react";
import { Link } from "react-router-dom";
import { Computer, Link2, Radio, ShieldCheck, Unplug } from "lucide-react";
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
import {
  addDevice,
  addInternetDevice,
  createPairingInvitation,
  errorMessage,
  pairWithInvitation,
  respondToPairing,
  revokePairingInvitation,
  revokeController,
  startHost,
  stopHost,
} from "@/lib/tauri";

/** Pairing and hosting are always initiated by the local user. */
export function DevicesPage() {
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
  const [issued, setIssued] = useState<[string, number] | null>(null);
  const [adding, setAdding] = useState(false);
  const [revoke, setRevoke] = useState<string | null>(null);

  async function add() {
    if (!address.trim() || adding) return;
    setAdding(true);
    try {
      await addDevice(address.trim());
      setAddress("");
      devices.refresh();
      toast.success("Address added");
    } catch (error) {
      toast.error("Could not reach device", {
        description: errorMessage(error),
      });
    } finally {
      setAdding(false);
    }
  }

  async function addInternet() {
    if (adding || !relayUrl.trim() || !ticket.trim()) return;
    setAdding(true);
    try {
      await addInternetDevice(
        relayUrl.trim(),
        ticket.trim(),
        relayToken.trim(),
      );
      setTicket("");
      devices.refresh();
      toast.success("Internet device added");
    } catch (error) {
      toast.error("Could not reach device", {
        description: errorMessage(error),
      });
    } finally {
      setAdding(false);
    }
  }

  async function redeem() {
    if (adding || !invitation.trim()) return;
    setAdding(true);
    try {
      await pairWithInvitation(
        invitation.trim(),
        invitationAddress.trim() || undefined,
      );
      setInvitation("");
      setInvitationAddress("");
      devices.refresh();
      toast.success("Computer paired");
    } catch (error) {
      toast.error("Could not pair", { description: errorMessage(error) });
    } finally {
      setAdding(false);
    }
  }

  async function issue() {
    try {
      if (host.status !== "ready") return;
      if (!host.data.active) {
        if (hostRelay.trim() && !hostRelay.trim().startsWith("https://")) {
          toast.error("Enter a valid HTTPS relay URL first");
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
      toast.error("Could not create invitation", {
        description: errorMessage(error),
      });
    }
  }

  async function revokeInvite() {
    try {
      await revokePairingInvitation();
      setIssued(null);
      toast.success("Invitation revoked");
    } catch (error) {
      toast.error("Could not revoke invitation", {
        description: errorMessage(error),
      });
    }
  }

  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Devices"
        description="Discover computers and manage trusted connections."
      />
      <div className="grid items-start gap-4 p-6 xl:grid-cols-[minmax(0,1.4fr)_minmax(300px,1fr)]">
        <SavedConnections />
        <Card>
          <CardHeader>
            <CardTitle className="flex items-center gap-2">
              <Computer className="size-4" /> <Localized text={"Computers"} />
            </CardTitle>
            <CardDescription>
              <Localized
                text={
                  "Nearby devices appear automatically. Add an IP address for a VPN or another network."
                }
              />
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-4">
            <form
              className="space-y-2 rounded-lg border p-3"
              onSubmit={(event) => {
                event.preventDefault();
                void redeem();
              }}
            >
              <p className="font-medium">
                <Localized text={"Pair with an invitation"} />
              </p>
              <p className="text-xs text-muted-foreground">
                <Localized
                  text={
                    "Paste an invitation created on the host. The host can create it ahead of time. Nearby computers are found automatically."
                  }
                />
              </p>
              <Input
                aria-label="Pairing invitation"
                placeholder="relay-invite1.…"
                type="password"
                autoComplete="off"
                value={invitation}
                onChange={(event) => setInvitation(event.target.value)}
              />
              <Input
                aria-label="Optional host IP and port"
                placeholder="Host IP:port if not discovered"
                value={invitationAddress}
                onChange={(event) => setInvitationAddress(event.target.value)}
              />
              <Button type="submit" disabled={adding || !invitation.trim()}>
                <ShieldCheck /> <Localized text={"Pair computer"} />
              </Button>
            </form>
            {host.status === "ready" && host.data.controllerDiscoveryError && (
              <p role="status" className="text-sm text-muted-foreground">
                <Localized
                  text={
                    "Automatic discovery is unavailable. Add the device by IP."
                  }
                />
              </p>
            )}
            <form
              className="flex gap-2"
              onSubmit={(event) => {
                event.preventDefault();
                void add();
              }}
            >
              <Input
                aria-label="Device IP and port"
                placeholder="192.168.1.20:51820"
                value={address}
                onChange={(event) => setAddress(event.target.value)}
              />
              <Button
                type="submit"
                variant="outline"
                disabled={adding || !address.trim()}
              >
                <Link2 />
                {adding ? (
                  <Localized text={"Adding…"} />
                ) : (
                  <Localized text={"Add"} />
                )}
              </Button>
            </form>
            <details className="space-y-2 text-sm">
              <summary className="cursor-pointer">
                <Localized text={"Add an internet device"} />
              </summary>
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
                  adding ||
                  !relayUrl.trim().startsWith("https://") ||
                  !ticket.trim().startsWith("relay1.")
                }
                onClick={() => void addInternet()}
              >
                <Localized text={"Add internet device"} />
              </Button>
            </details>
            {devices.status === "loading" && (
              <p className="text-sm text-muted-foreground">
                <Localized text={"Looking for devices…"} />
              </p>
            )}
            {devices.status === "error" && (
              <p role="alert" className="text-sm text-destructive">
                {devices.message}
              </p>
            )}
            {devices.status === "ready" && devices.data.length === 0 && (
              <div className="rounded-lg border border-dashed p-5 text-sm text-muted-foreground">
                <Radio className="mb-2 size-5" />
                <p className="font-medium text-foreground">
                  <Localized text={"No computers found"} />
                </p>
                <p className="mt-1">
                  Start the host on another computer, or enter its IP and
                  pairing port above.
                </p>
              </div>
            )}
            {devices.status === "ready" &&
              devices.data.map((device) => (
                <div
                  key={device.deviceId}
                  className="space-y-3 rounded-lg border p-4"
                >
                  <div className="flex flex-wrap items-start justify-between gap-2">
                    <div className="min-w-0">
                      <p className="font-medium">{device.name}</p>
                      <p className="break-all text-xs text-muted-foreground">
                        {device.os} ·{" "}
                        {device.internet
                          ? "Self-hosted tunnel"
                          : device.endpoint}
                      </p>
                    </div>
                    <Badge variant={device.trusted ? "secondary" : "outline"}>
                      {device.trusted ? "Trusted" : "Unpaired"}
                    </Badge>
                  </div>
                  {device.trusted && (
                    <p className="text-xs text-muted-foreground">
                      Control channel · {device.state}
                    </p>
                  )}
                  <p className="break-all font-mono text-xs text-muted-foreground">
                    {device.deviceId}
                  </p>
                  {device.detail && (
                    <p className="text-xs text-muted-foreground">
                      {device.detail}
                    </p>
                  )}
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
                  <div className="flex flex-wrap gap-2">
                    {device.pairingCode ? (
                      <>
                        <Button
                          size="sm"
                          onClick={() =>
                            void devices.actions.confirmPairing(device.deviceId)
                          }
                        >
                          <Localized text={"Codes match"} />
                        </Button>
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={() =>
                            void devices.actions.cancelPairing(device.deviceId)
                          }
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
                        <Button size="sm" asChild>
                          <Link
                            to={`/remote-desktop?device=${device.deviceId}`}
                          >
                            <Localized text={"Open desktop"} />
                          </Link>
                        </Button>
                        {revoke === device.deviceId ? (
                          <>
                            <Button
                              size="sm"
                              variant="destructive"
                              onClick={() => {
                                void devices.actions.forget(device.deviceId);
                                setRevoke(null);
                              }}
                            >
                              <Localized text={"Confirm forget"} />
                            </Button>
                            <Button
                              size="sm"
                              variant="outline"
                              onClick={() => setRevoke(null)}
                            >
                              <Localized text={"Cancel"} />
                            </Button>
                          </>
                        ) : (
                          <Button
                            size="sm"
                            variant="outline"
                            onClick={() => setRevoke(device.deviceId)}
                          >
                            <Localized text={"Forget"} />
                          </Button>
                        )}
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
                  {device.trusted && (
                    <DeviceActions
                      id={device.deviceId}
                      endpoint={device.endpoint}
                    />
                  )}
                </div>
              ))}
          </CardContent>
        </Card>
        <Card>
          <CardHeader>
            <CardTitle className="flex items-center gap-2">
              <Radio className="size-4" />{" "}
              <Localized text={"Host this computer"} />
            </CardTitle>
            <CardDescription>
              <Localized
                text={
                  "Create an invitation to pair later. Start screen sharing in Remote Desktop."
                }
              />
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-4 text-sm">
            {host.status === "loading" && (
              <p>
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
                <div className="space-y-2 rounded-lg border p-3">
                  <p className="font-medium">
                    <Localized text={"Pairing invitation"} />
                  </p>
                  <p className="text-xs text-muted-foreground">
                    Create a one-use invitation valid for 24 hours. This starts
                    the pairing service if needed. Share it privately with the
                    controller. Creating another revokes the previous one.
                  </p>
                  {issued && (
                    <>
                      <Input
                        aria-label="Generated pairing invitation"
                        readOnly
                        value={issued[0]}
                        onFocus={(event) => event.target.select()}
                      />
                      <p className="text-xs text-muted-foreground">
                        <Localized text={"Expires"} />{" "}
                        {new Date(issued[1]).toLocaleString()}
                      </p>
                    </>
                  )}
                  <div className="flex flex-wrap gap-2">
                    <Button
                      type="button"
                      variant="outline"
                      onClick={() => void issue()}
                    >
                      {issued ? "Replace invitation" : "Create invitation"}
                    </Button>
                    <Button
                      type="button"
                      variant="ghost"
                      onClick={() => void revokeInvite()}
                    >
                      <Localized text={"Revoke invitation"} />
                    </Button>
                  </div>
                </div>
                <div className="flex items-center justify-between gap-2">
                  <Badge variant={host.data.active ? "secondary" : "outline"}>
                    {host.data.active ? "Pairing active" : "Stopped"}
                  </Badge>
                  {host.data.address && (
                    <span className="font-mono text-xs text-muted-foreground">
                      {host.data.address}
                    </span>
                  )}
                </div>
                <p className="break-all font-mono text-xs text-muted-foreground">
                  {host.data.fingerprint}
                </p>
                {host.data.discoveryError && (
                  <p className="text-xs text-muted-foreground">
                    <Localized text={"Discovery unavailable. Connect by IP."} />{" "}
                    {host.data.discoveryError}
                  </p>
                )}
                {host.data.hostError && (
                  <p role="alert" className="text-sm text-destructive">
                    <Localized text={"Host recovery failed and will retry."} />{" "}
                    {host.data.hostError}
                  </p>
                )}
                {host.data.internetTicket && (
                  <label className="block space-y-1">
                    <span>Pairing ticket · select to copy</span>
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
                  <Button
                    variant="outline"
                    onClick={() => void host.run(stopHost)}
                  >
                    <Unplug />
                    <Localized text={"Stop pairing service"} />
                  </Button>
                ) : (
                  <>
                    <Input
                      aria-label="Host listen address"
                      placeholder="0.0.0.0:51820 (default)"
                      value={bind}
                      onChange={(event) => setBind(event.target.value)}
                    />
                    <label className="block space-y-1">
                      <span>
                        <Localized text={"Self-hosted relay URL (optional)"} />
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
                {host.data.pending.map((request) => (
                  <div
                    key={request.requestId}
                    className="space-y-2 rounded-lg border p-3"
                  >
                    <p className="font-medium">
                      Pairing request from {request.controllerName}
                    </p>
                    <p className="break-all font-mono text-xs text-muted-foreground">
                      {request.controllerId}
                    </p>
                    <p>
                      <Localized
                        text={"Compare this code on the controller."}
                      />
                    </p>
                    <p className="font-mono text-xl font-semibold">
                      {request.code}
                    </p>
                    <div className="flex gap-2">
                      <Button
                        size="sm"
                        onClick={() =>
                          void host.run(() =>
                            respondToPairing(request.requestId, true),
                          )
                        }
                      >
                        <Localized text={"Codes match · Approve"} />
                      </Button>
                      <Button
                        size="sm"
                        variant="outline"
                        onClick={() =>
                          void host.run(() =>
                            respondToPairing(request.requestId, false),
                          )
                        }
                      >
                        <Localized text={"Deny"} />
                      </Button>
                    </div>
                  </div>
                ))}
                {host.data.trusted.length > 0 && (
                  <p className="font-medium">
                    <Localized text={"Trusted controllers"} />
                  </p>
                )}
                {host.data.trusted.map((device) => (
                  <div
                    key={device.deviceId}
                    className="space-y-2 rounded-md border p-3"
                  >
                    <p>
                      {device.name} · {device.os}
                    </p>
                    <p className="break-all font-mono text-xs text-muted-foreground">
                      {device.deviceId}
                    </p>
                    {revoke === device.deviceId ? (
                      <div className="flex gap-2">
                        <Button
                          size="sm"
                          variant="destructive"
                          onClick={() => {
                            void host.run(() =>
                              revokeController(device.deviceId),
                            );
                            setRevoke(null);
                          }}
                        >
                          <Localized text={"Confirm revoke"} />
                        </Button>
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={() => setRevoke(null)}
                        >
                          <Localized text={"Cancel"} />
                        </Button>
                      </div>
                    ) : (
                      <Button
                        size="sm"
                        variant="outline"
                        onClick={() => setRevoke(device.deviceId)}
                      >
                        <Localized text={"Revoke"} />
                      </Button>
                    )}
                  </div>
                ))}
              </>
            )}
          </CardContent>
        </Card>
      </div>
    </div>
  );
}
