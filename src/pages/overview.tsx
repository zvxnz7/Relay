import { ViewerMode } from "@/components/viewer-mode";
import { useQuickConnect } from "@/hooks/use-quick-connect";
import { Localized } from "@/components/localized";
import { useSession } from "@/hooks/use-session";
import { useLocale } from "@/hooks/use-locale";
import { useDevices } from "@/hooks/use-devices";
import { relayId } from "@/lib/device-id";
import { Monitor, Radio } from "lucide-react";
import { Link } from "react-router-dom";
import { Button } from "@/components/ui/button";
import { PageHeader } from "@/components/layout/page-header";
import { DetailRow } from "@/components/detail-row";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Skeleton } from "@/components/ui/skeleton";
import { useAppInfo } from "@/hooks/use-app-info";
import { osDisplayName } from "@/lib/format";

function MachineInfo() {
  const { t } = useLocale();
  const state = useAppInfo();

  if (state.status === "loading") {
    return (
      <div
        className="space-y-2.5"
        aria-label={t("Loading machine information")}
      >
        <Skeleton className="h-4 w-full" />
        <Skeleton className="h-4 w-4/5" />
        <Skeleton className="h-4 w-3/5" />
      </div>
    );
  }

  if (state.status === "error") {
    return (
      <div className="space-y-1 text-[13px]">
        <p className="text-muted-foreground">
          <Localized text={"Machine information is unavailable."} />
        </p>
        <p className="text-xs text-muted-foreground/80">{state.message}</p>
        <p className="text-xs text-muted-foreground/80">
          {t("Start Relay with")}{" "}
          <code className="font-mono">npm run tauri dev</code>{" "}
          {t("to load real host data.")}
        </p>
      </div>
    );
  }

  const { data } = state;
  return (
    <div className="divide-y divide-border/60">
      <DetailRow label="Hostname">{data.hostname}</DetailRow>
      <DetailRow label="Operating system">{osDisplayName(data.os)}</DetailRow>
      <DetailRow label="Architecture">{data.arch}</DetailRow>
      <DetailRow label="Relay version">v{data.version}</DetailRow>
    </div>
  );
}

/**
 * Overview: real host information plus an honest status of what is and is
 * not connected yet. Nothing is simulated.
 */
export function OverviewPage() {
  const { session, live } = useSession();
  const { t } = useLocale();
  const devices = useDevices();
  const { connecting, failure, connect, mode } = useQuickConnect();
  const targets =
    devices.status === "ready"
      ? devices.data.filter((d) => d.trusted && d.endpoint && !d.internet)
      : [];
  const count = live.filter((item) => item.phase === "connected").length;
  const paired =
    devices.status === "ready"
      ? devices.data.filter((device) => device.trusted).length
      : null;
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Overview"
        description="Status of Relay and the machine it runs on."
      />
      <div className="grid flex-1 content-start gap-4 p-6 lg:grid-cols-3">
        <Card>
          <CardHeader>
            <CardTitle>
              <Localized text={"This machine"} />
            </CardTitle>
            <CardDescription>
              <Localized text={"The computer Relay runs on."} />
            </CardDescription>
          </CardHeader>
          <CardContent>
            <MachineInfo />
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>
              <Localized text={"Devices"} />
            </CardTitle>
            <CardDescription>
              <Localized text={"Computers paired with Relay."} />
            </CardDescription>
          </CardHeader>
          <CardContent>
            <div className="flex items-baseline gap-2">
              <span className="text-3xl font-semibold tracking-tight">
                {paired ?? "—"}
              </span>
              <Badge variant="secondary" className="translate-y-[-2px]">
                <Radio className="size-3" aria-hidden />
                {t("Saved trust")}
              </Badge>
            </div>
            <p className="mt-3 text-[13px] leading-relaxed text-muted-foreground">
              {devices.status === "error"
                ? devices.message
                : t("Manage discovery and trusted computers in Devices.")}
            </p>
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>
              <Localized text={"Sessions"} />
            </CardTitle>
            <CardDescription>
              <Localized text={"Active remote desktop sessions."} />
            </CardDescription>
          </CardHeader>
          <CardContent>
            <div className="flex items-baseline gap-2">
              <span className="text-3xl font-semibold tracking-tight">
                {count}
              </span>
              <span className="text-[13px] text-muted-foreground">
                {t("active")}
              </span>
            </div>
            <p className="mt-3 text-[13px] leading-relaxed text-muted-foreground">
              {session?.detail ||
                t("Open Remote Desktop to connect or share this computer.")}
            </p>
          </CardContent>
        </Card>

        {targets.length > 0 ? (
          <Card className="lg:col-span-3 lg:row-start-1">
            <CardHeader>
              <CardTitle>{t("Quick connect")}</CardTitle>
              <ViewerMode mode={mode} />
            </CardHeader>
            <CardContent>
              <ul className="grid gap-3 xl:grid-cols-2">
                {targets.map((device) => {
                  const active = live.find(
                    (item) => !item.host && item.peer === device.deviceId,
                  );
                  const failed = failure?.peer === device.deviceId;
                  return (
                    <li
                      key={device.deviceId}
                      className="flex flex-wrap items-center gap-3 rounded-lg border bg-muted/20 p-4"
                    >
                      <div className="rounded-lg bg-primary/10 p-2 text-primary">
                        <Monitor className="size-5" aria-hidden />
                      </div>
                      <div className="min-w-0 flex-1">
                        <p className="truncate text-sm font-medium">
                          {device.name}
                        </p>
                        <p className="text-xs text-muted-foreground">
                          {relayId(device.deviceId)} · {device.os}
                        </p>
                        <p className="text-xs text-muted-foreground">
                          {active ? t(active.phase) : device.endpoint}
                          {active?.videoFps != null &&
                            " · " + active.videoFps + " FPS"}
                        </p>
                        {failed && (
                          <p
                            role="alert"
                            className="break-words text-sm text-destructive"
                          >
                            {failure.message}
                          </p>
                        )}
                      </div>
                      {active ? (
                        <Button size="sm" asChild>
                          <Link
                            to={"/remote-desktop?device=" + device.deviceId}
                          >
                            {t("Open Remote Desktop")}
                          </Link>
                        </Button>
                      ) : (
                        <Button
                          size="sm"
                          disabled={
                            Boolean(connecting) || device.state === "connecting"
                          }
                          onClick={() =>
                            void connect(device.deviceId, device.endpoint!)
                          }
                        >
                          {t(
                            connecting === device.deviceId ||
                              device.state === "connecting"
                              ? "Connecting…"
                              : failed
                                ? "Retry"
                                : "Connect",
                          )}
                        </Button>
                      )}
                    </li>
                  );
                })}
              </ul>
            </CardContent>
          </Card>
        ) : (
          <Card className="lg:col-span-3">
            <CardHeader>
              <CardTitle>
                <Localized text={"Getting connected"} />
              </CardTitle>
              <CardDescription>
                <Localized
                  text={"Connect two computers you trust in three steps."}
                />
              </CardDescription>
            </CardHeader>
            <CardContent>
              <ol className="divide-y divide-border/60">
                {[
                  {
                    title: "Start the host",
                    detail:
                      "On the other PC, open Devices, start pairing and find its Relay ID.",
                    to: "/devices",
                    action: "Open Devices",
                  },
                  {
                    title: "Pair both computers",
                    detail:
                      "Enter that ID in Devices and compare the codes. Choose Pair and allow access on the host and Connect here.",
                    to: "/devices",
                    action: "Review devices",
                  },
                  {
                    title: "Share a desktop",
                    detail:
                      "Next time, click Connect here while Relay is running on the host. Change screens in Remote Desktop.",
                    to: "/remote-desktop",
                    action: "Open Remote Desktop",
                  },
                ].map((step, index) => (
                  <li
                    key={t(step.title)}
                    className="flex items-center gap-3 py-2.5"
                  >
                    <span className="flex size-6 shrink-0 items-center justify-center rounded-full bg-muted text-xs font-medium">
                      {index + 1}
                    </span>
                    <div className="min-w-0 flex-1">
                      <p className="text-[13px] font-medium">{t(step.title)}</p>
                      <p className="text-xs text-muted-foreground">
                        {t(step.detail)}
                      </p>
                    </div>
                    <Button asChild size="sm" variant="outline">
                      <Link to={step.to}>{t(step.action)}</Link>
                    </Button>
                  </li>
                ))}
              </ol>
            </CardContent>
          </Card>
        )}
      </div>
    </div>
  );
}
