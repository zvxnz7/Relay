import { toast } from "sonner";
import { useHost } from "@/hooks/use-host";
import { usePairAndConnect } from "@/hooks/use-pair-and-connect";
import { ViewerMode } from "@/components/viewer-mode";
import { useQuickConnect } from "@/hooks/use-quick-connect";
import { Localized } from "@/components/localized";
import { useSession } from "@/hooks/use-session";
import { useLocale } from "@/hooks/use-locale";
import { useDevices } from "@/hooks/use-devices";
import { relayId } from "@/lib/device-id";
import {
  ArrowUpRight,
  Copy,
  Monitor,
  Radio,
  Plus,
  ShieldCheck,
} from "lucide-react";
import { Link } from "react-router-dom";
import { Button } from "@/components/ui/button";
import { PageHeader } from "@/components/layout/page-header";
import { DetailRow } from "@/components/detail-row";
import { Card, CardContent } from "@/components/ui/card";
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
    <details className="rounded-lg border px-4 py-3">
      <summary className="cursor-pointer text-sm font-medium">
        {t("This machine")}
      </summary>
      <div className="divide-y divide-border/60">
        <DetailRow label="Hostname">{data.hostname}</DetailRow>
        <DetailRow label="Operating system">{osDisplayName(data.os)}</DetailRow>
        <DetailRow label="Architecture">{data.arch}</DetailRow>
        <DetailRow label="Relay version">v{data.version}</DetailRow>
      </div>
    </details>
  );
}

export function OverviewPage() {
  const { t } = useLocale();
  const devices = useDevices();
  const host = useHost();
  const { live } = useSession();
  const { connecting, failure, connect, mode } = useQuickConnect();
  const { pairAndConnect, waiting, stopWaiting } = usePairAndConnect(connect);
  const local = host.status === "ready" ? host.data : undefined;
  const id = local ? relayId(local.fingerprint) : "";
  const targets =
    devices.status === "ready"
      ? devices.data
          .filter((d) => d.deviceId !== local?.fingerprint)
          .sort(
            (a, b) =>
              Number(b.trusted) - Number(a.trusted) ||
              a.name.localeCompare(b.name),
          )
      : [];
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Overview"
        description="Choose a computer to connect."
      />
      <div className="space-y-5 p-6">
        <Card>
          <CardContent className="flex flex-wrap items-center justify-between gap-4">
            <div>
              <div className="flex items-center gap-2 text-xs text-muted-foreground">
                <Radio className="size-4 text-primary" />
                {t("Your Relay ID")}
              </div>
              <div className="flex items-center gap-2">
                <span className="select-all font-mono text-2xl font-semibold tracking-wider">
                  {id || "—"}
                </span>
                <Button
                  size="icon-sm"
                  variant="ghost"
                  aria-label={t("Copy")}
                  disabled={!id}
                  onClick={async () => {
                    try {
                      await navigator.clipboard.writeText(id);
                      toast.success(t("Relay ID copied"));
                    } catch {
                      toast.error(
                        t("Clipboard unavailable. Select and copy the ID."),
                      );
                    }
                  }}
                >
                  <Copy />
                </Button>
              </div>
              <div className="text-xs text-muted-foreground">
                {host.status === "error"
                  ? host.message
                  : local?.hostError ||
                    local?.discoveryError ||
                    local?.controllerDiscoveryError ||
                    t(
                      local?.active
                        ? "Ready for requests"
                        : local
                          ? "Pairing paused"
                          : "Loading host status…",
                    )}
              </div>
            </div>
            <ViewerMode mode={mode} />
          </CardContent>
        </Card>
        <div className="flex items-center justify-between gap-3">
          <h2 className="flex items-center gap-2 text-base font-semibold">
            {t("Computers")}
            <Badge variant="secondary">{targets.length}</Badge>
          </h2>
          <Button size="sm" variant="outline" asChild>
            <Link to="/devices">
              <Plus />
              {t("Open Devices")}
            </Link>
          </Button>
        </div>
        {devices.status === "error" && (
          <p role="alert">
            {devices.message}{" "}
            <Button size="sm" variant="outline" onClick={devices.refresh}>
              {t("Retry")}
            </Button>
          </p>
        )}
        {devices.status === "loading" && (
          <p role="status">{t("Looking for devices…")}</p>
        )}
        {waiting && (
          <div role="status" className="flex items-center gap-2 text-sm">
            {t("Waiting for the host to share a screen…")}
            <Button size="sm" variant="outline" onClick={stopWaiting}>
              {t("Stop waiting")}
            </Button>
          </div>
        )}
        {devices.status === "ready" && !targets.length && (
          <div className="flex flex-col items-center gap-2 rounded-xl border border-dashed p-8 text-center">
            <Monitor className="mb-1 size-8 text-muted-foreground" />
            <h3 className="font-medium">{t("Getting connected")}</h3>
            <p className="max-w-md text-sm text-muted-foreground">
              {t(
                "Open Relay on another computer on this network. When it appears here, select it and compare the codes once.",
              )}
            </p>
            <Button variant="link" asChild>
              <Link to="/remote-desktop">{t("Open Remote Desktop")}</Link>
            </Button>
          </div>
        )}
        <ul className="grid gap-3 [grid-template-columns:repeat(auto-fill,minmax(min(100%,15rem),1fr))]">
          {targets.map((device) => {
            const peer = device.deviceId;
            const active = live.find((s) => !s.host && s.peer === peer);
            const code = device.pairingCode;
            const direct = device.endpoint && !device.internet;
            const failed = failure?.peer === peer;
            const busy =
              connecting === peer ||
              waiting === peer ||
              (!code && ["connecting", "pairing"].includes(device.state));
            const action = active
              ? "Open Remote Desktop"
              : !direct
                ? "Advanced desktop options"
                : busy
                  ? "Connecting…"
                  : code
                    ? "Codes match · Connect"
                    : !device.trusted
                      ? "Pair"
                      : failed
                        ? "Retry"
                        : "Connect";
            const body = (
              <>
                <span className="flex w-full items-center justify-between gap-2">
                  <span className="rounded-lg bg-primary/10 p-2.5 text-primary">
                    <Monitor className="size-6!" />
                  </span>
                  <Badge variant="secondary" className="gap-1">
                    {device.trusted && <ShieldCheck className="size-3!" />}
                    {t(active?.phase ?? device.state)}
                  </Badge>
                </span>
                <span className="mt-1 w-full truncate text-base font-semibold">
                  {device.name}
                </span>
                <span className="w-full truncate text-xs text-muted-foreground">
                  {osDisplayName(device.os)} · {relayId(peer)}
                </span>
                {active?.videoFps != null && (
                  <span className="text-xs">{active.videoFps} FPS</span>
                )}
                {code && !waiting && (
                  <span className="whitespace-normal text-xs">
                    {t("Compare this code with the host before confirming.")}{" "}
                    <strong className="block font-mono text-lg tracking-wider">
                      {code}
                    </strong>
                  </span>
                )}
                <span className="mt-auto flex w-full items-center justify-between border-t pt-2 text-xs text-primary">
                  {t(action)}
                  <ArrowUpRight />
                </span>
              </>
            );
            const style =
              "group h-auto min-h-44 w-full min-w-0 flex-col items-start justify-start gap-1.5 rounded-xl border bg-card p-4 text-left shadow-none transition-colors hover:border-primary/60 hover:bg-muted/60";
            return (
              <li key={peer} className="min-w-0 space-y-2">
                {active || !direct ? (
                  <Button variant="outline" className={style} asChild>
                    <Link to={"/remote-desktop?device=" + peer}>{body}</Link>
                  </Button>
                ) : (
                  <Button
                    variant="outline"
                    className={style}
                    disabled={Boolean(connecting || waiting || busy)}
                    onClick={() => {
                      if (code) void pairAndConnect(peer, code);
                      else if (device.trusted)
                        void connect(peer, device.endpoint!);
                      else void devices.actions.pair(peer);
                    }}
                  >
                    {body}
                  </Button>
                )}
                {code && (
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => {
                      if (waiting === peer) stopWaiting();
                      void devices.actions.cancelPairing(peer);
                    }}
                  >
                    {t("Cancel")}
                  </Button>
                )}
                {failed && (
                  <p
                    role="alert"
                    className="break-words text-xs text-destructive"
                  >
                    {failure.message}
                  </p>
                )}
                {device.state === "failed" && device.detail && (
                  <p className="break-words text-xs text-muted-foreground">
                    {device.detail}
                  </p>
                )}
              </li>
            );
          })}
        </ul>
        <MachineInfo />
      </div>
    </div>
  );
}
