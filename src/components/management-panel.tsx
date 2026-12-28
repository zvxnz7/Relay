import { Localized } from "@/components/localized";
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
import { useLocale } from "@/hooks/use-locale";
import { PowerPanel } from "@/components/power-panel";
import { errorMessage } from "@/lib/tauri";
import { ServerAdministration } from "@/components/server-administration";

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
  ["services", "Legacy Linux service listings"],
  ["adminRead", "Server inventories and logs"],
  ["adminControl", "Server control and container terminals"],
  ["processes", "Process list"],
  ["terminateProcesses", "Process termination"],
] as const;

export function HostPermissions() {
  const { t } = useLocale();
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
        <CardTitle>
          <Localized text={"Permissions on this computer"} />
        </CardTitle>
        <CardDescription>
          <Localized
            text={
              "Grant individual capabilities to a paired controller. Shell access runs with this account's privileges."
            }
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        {controllers.length ? (
          <>
            <select
              aria-label={t("Paired controller")}
              className="w-full rounded-md border bg-background p-2 text-sm"
              value={peer}
              onChange={(e) => {
                setPeer(e.target.value);
                setDraft(grants[e.target.value] ?? none);
                setMessage("");
              }}
            >
              <option value="">{t("Select a controller")}</option>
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
                    {t(title)}
                    <Switch
                      aria-label={t(title)}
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
                  <Localized text={"Save permissions"} />
                </Button>
              </>
            )}
          </>
        ) : (
          <p className="text-sm text-muted-foreground">
            <Localized text="Pair an incoming controller in" />{" "}
            <Link className="underline" to="/devices">
              <Localized text={"Devices"} />
            </Link>{" "}
            <Localized text="to configure permissions." />
          </p>
        )}
        <p role="status" className="text-sm text-muted-foreground">
          {t(message)}
        </p>
      </CardContent>
    </Card>
  );
}

export function ManagementPanel({
  peer,
  endpoint,
  os,
}: {
  peer?: string;
  endpoint: string;
  os?: string;
}) {
  const { t } = useLocale();
  const [message, setMessage] = useState("");
  const [mac, setMac] = useState("");
  const [wakeAddress, setWakeAddress] = useState("");
  const ready = Boolean(peer && endpoint.trim());

  return (
    <>
      <Card>
        <CardHeader>
          <CardTitle>
            <Localized text={"Remote management"} />
          </CardTitle>
          <CardDescription>
            <Localized
              text={
                "Choose a paired host above. The host must grant each operation locally. Shell access runs as the host account."
              }
            />
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-4">
          {!ready && (
            <p className="text-sm text-muted-foreground">
              <Localized text={"Select a remote host to enable management."} />
            </p>
          )}
          {ready && peer && (
            <ServerAdministration
              peer={peer}
              endpoint={endpoint.trim()}
              os={os}
            />
          )}
          {ready && peer && (
            <Suspense
              fallback={
                <p className="text-sm text-muted-foreground">
                  <Localized text={"Loading terminal…"} />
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
          <p role="status" className="text-sm text-muted-foreground">
            {t(message)}
          </p>
        </CardContent>
      </Card>
      {ready && peer && <PowerPanel peer={peer} endpoint={endpoint.trim()} />}
      <Card>
        <CardHeader>
          <CardTitle>
            <Localized text={"Wake-on-LAN"} />
          </CardTitle>
          <CardDescription>
            <Localized text="Send a local magic packet to a device's network address." />
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          <Input
            aria-label={t("MAC address")}
            placeholder="00:11:22:33:44:55"
            value={mac}
            onChange={(e) => setMac(e.target.value)}
          />
          <Input
            aria-label={t("Wake destination")}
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
            <Localized text={"Send wake packet"} />
          </Button>
        </CardContent>
      </Card>
    </>
  );
}
