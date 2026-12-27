import { useState } from "react";
import { Link } from "react-router-dom";
import { Computer, Link2, Radio, ShieldCheck, Unplug } from "lucide-react";
import { toast } from "sonner";
import { PageHeader } from "@/components/layout/page-header";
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
  errorMessage,
  respondToPairing,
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

  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Devices"
        description="Discover computers and manage trusted connections."
      />
      <div className="grid items-start gap-4 p-6 xl:grid-cols-[minmax(0,1.4fr)_minmax(300px,1fr)]">
        <Card>
          <CardHeader>
            <CardTitle className="flex items-center gap-2">
              <Computer className="size-4" /> Computers
            </CardTitle>
            <CardDescription>
              Nearby devices appear automatically. Add an IP address for a VPN
              or another network.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-4">
            {host.status === "ready" && host.data.controllerDiscoveryError && (
              <p role="status" className="text-sm text-muted-foreground">
                Automatic discovery is unavailable. Add the device by IP.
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
                {adding ? "Adding…" : "Add"}
              </Button>
            </form>
            {devices.status === "loading" && (
              <p className="text-sm text-muted-foreground">
                Looking for devices…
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
                  No computers found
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
                        {device.os} · {device.endpoint}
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
                        Compare this code with the host before confirming.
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
                          Codes match
                        </Button>
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={() =>
                            void devices.actions.cancelPairing(device.deviceId)
                          }
                        >
                          Cancel
                        </Button>
                      </>
                    ) : device.state === "pairing" ||
                      device.state === "connecting" ? (
                      <span className="text-sm text-muted-foreground">
                        Connecting…
                      </span>
                    ) : device.trusted ? (
                      <>
                        <Button size="sm" asChild>
                          <Link
                            to={`/remote-desktop?device=${device.deviceId}`}
                          >
                            Open desktop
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
                              Confirm forget
                            </Button>
                            <Button
                              size="sm"
                              variant="outline"
                              onClick={() => setRevoke(null)}
                            >
                              Cancel
                            </Button>
                          </>
                        ) : (
                          <Button
                            size="sm"
                            variant="outline"
                            onClick={() => setRevoke(device.deviceId)}
                          >
                            Forget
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
                        Pair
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
              <Radio className="size-4" /> Host this computer
            </CardTitle>
            <CardDescription>
              Accept pairing requests here. Start screen sharing in Remote
              Desktop.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-4 text-sm">
            {host.status === "loading" && <p>Loading host status…</p>}
            {host.status === "error" && (
              <p role="alert" className="text-destructive">
                {host.message}
              </p>
            )}
            {host.status === "ready" && (
              <>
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
                    Discovery unavailable. Connect by IP.{" "}
                    {host.data.discoveryError}
                  </p>
                )}
                {host.data.hostError && (
                  <p role="alert" className="text-sm text-destructive">
                    Host recovery failed and will retry. {host.data.hostError}
                  </p>
                )}
                {host.data.hostError && (
                  <Button
                    variant="outline"
                    onClick={() => void host.run(stopHost)}
                  >
                    Cancel host recovery
                  </Button>
                )}
                {host.data.active ? (
                  <Button
                    variant="outline"
                    onClick={() => void host.run(stopHost)}
                  >
                    <Unplug />
                    Stop pairing service
                  </Button>
                ) : (
                  <>
                    <Input
                      aria-label="Host listen address"
                      placeholder="0.0.0.0:51820 (default)"
                      value={bind}
                      onChange={(event) => setBind(event.target.value)}
                    />
                    <Button
                      onClick={() =>
                        void host.run(() => startHost(bind.trim() || undefined))
                      }
                    >
                      <Radio />
                      Start pairing service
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
                    <p>Compare this code on the controller.</p>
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
                        Codes match · Approve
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
                        Deny
                      </Button>
                    </div>
                  </div>
                ))}
                {host.data.trusted.length > 0 && (
                  <p className="font-medium">Trusted controllers</p>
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
                          Confirm revoke
                        </Button>
                        <Button
                          size="sm"
                          variant="outline"
                          onClick={() => setRevoke(null)}
                        >
                          Cancel
                        </Button>
                      </div>
                    ) : (
                      <Button
                        size="sm"
                        variant="outline"
                        onClick={() => setRevoke(device.deviceId)}
                      >
                        Revoke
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
