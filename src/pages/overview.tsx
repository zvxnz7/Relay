import { useNavigate } from "react-router-dom";
import { ConnectBar } from "@/components/connect-bar";
import type { DeviceView } from "@/lib/tauri";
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
    <details className="min-w-48 py-1 text-muted-foreground">
      <summary className="cursor-pointer text-xs font-medium hover:text-foreground">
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
  const navigate = useNavigate();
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
  async function activate(device: DeviceView) {
    const peer = device.deviceId;
    if (
      live.some((s) => !s.host && s.peer === peer) ||
      !device.endpoint ||
      device.internet
    ) {
      navigate("/remote-desktop?device=" + peer);
    } else if (device.pairingCode) {
      await pairAndConnect(peer, device.pairingCode);
    } else if (device.trusted) {
      await connect(peer, device.endpoint);
    } else {
      await devices.actions.pair(peer);
    }
  }
  const problem =
    host.status === "error"
      ? host.message
      : local?.hostError ||
        local?.discoveryError ||
        local?.controllerDiscoveryError;
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Overview"
        actions={
          <>
            <span className="text-xs text-muted-foreground">
              {t("Your Relay ID")}
            </span>
            <Button
              variant="outline"
              aria-label={t("Copy") + " " + id}
              title={t("Copy")}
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
              <span className="select-text font-mono text-sm tracking-wider">
                {id || "—"}
              </span>
              <Copy className="text-muted-foreground" />
            </Button>
          </>
        }
      />
      <div className="mx-auto flex w-full max-w-[1160px] flex-1 flex-col gap-5 p-6 lg:p-8">
        <div className="flex flex-wrap items-start gap-4">
          <ConnectBar
            devices={targets}
            local={local?.fingerprint}
            busy={Boolean(
              connecting || waiting || devices.status !== "ready" || !local,
            )}
            activate={activate}
            refresh={devices.refresh}
          />
        </div>
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="flex items-center gap-2 text-base font-semibold">
            {t("Computers")}
            {targets.length > 0 && (
              <span className="text-sm font-normal text-muted-foreground">
                {targets.length}
              </span>
            )}
          </h2>
          <ViewerMode mode={mode} compact />
        </div>
        {problem && (
          <p role="alert" className="text-sm text-destructive">
            {problem}
          </p>
        )}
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
          <div className="flex min-h-64 flex-1 flex-col items-center justify-center gap-3 rounded-2xl border bg-card/40 p-6 text-center">
            <ConnectionIllustration />
            <h3 className="text-lg font-semibold tracking-tight">
              {t("Getting connected")}
            </h3>
            <p className="max-w-sm text-sm leading-6 text-muted-foreground">
              {t(
                "Open Relay on another computer on this network. When it appears here, select it and compare the codes once.",
              )}
            </p>
            <Button variant="outline" asChild>
              <Link to="/devices?add=1">
                <Plus />
                {t("Open Devices")}
              </Link>
            </Button>
          </div>
        )}
        <ul className="grid gap-4 empty:hidden [grid-template-columns:repeat(auto-fill,minmax(min(100%,15rem),1fr))]">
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
                <span className="relative mb-2 flex h-24 w-full items-center justify-center overflow-hidden rounded-lg bg-muted">
                  <span className="absolute inset-0 bg-linear-to-br from-primary/20 via-transparent to-primary/5" />
                  <Monitor
                    className="size-12! text-primary"
                    strokeWidth={1.35}
                  />
                  <Badge
                    variant="secondary"
                    className="absolute top-2 right-2 gap-1 bg-card text-[11px] font-medium capitalize"
                  >
                    <span
                      className={
                        device.state === "connected"
                          ? "size-1.5 rounded-full bg-success"
                          : "size-1.5 rounded-full bg-muted-foreground"
                      }
                    />
                    {t(active?.phase ?? device.state)}
                  </Badge>
                </span>
                <span className="mt-1 w-full truncate text-base font-semibold">
                  {device.name}
                </span>
                <span className="w-full truncate text-xs text-muted-foreground">
                  {device.trusted && (
                    <ShieldCheck className="mr-1 inline size-3.5! text-success" />
                  )}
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
                <span className="mt-2 flex w-full items-center justify-between border-t pt-3 text-xs text-primary">
                  {t(action)}
                  <ArrowUpRight />
                </span>
              </>
            );
            const style =
              "group h-auto min-h-44 w-full min-w-0 flex-col items-start justify-start gap-1.5 rounded-xl border bg-card p-3.5 text-left shadow-xs transition-all hover:-translate-y-0.5 hover:border-primary/60 hover:bg-muted/60";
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
                    onClick={() => void activate(device)}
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
        <footer className="mt-auto flex flex-wrap items-start justify-between gap-3 border-t pt-4">
          <MachineInfo />
          <Link
            to="/devices"
            className="flex items-center gap-2 py-1 text-xs text-muted-foreground hover:text-foreground"
          >
            <Radio
              aria-hidden
              className={local?.active ? "size-4 text-success" : "size-4"}
            />
            {t(
              local?.active
                ? "Ready for requests"
                : local
                  ? "Pairing paused"
                  : "Loading host status…",
            )}
          </Link>
        </footer>
      </div>
    </div>
  );
}

function ConnectionIllustration() {
  return (
    <svg
      aria-hidden
      viewBox="0 0 240 114"
      className="h-24 w-52 text-primary"
      fill="none"
      stroke="currentColor"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <ellipse
        cx="120"
        cy="58"
        rx="111"
        ry="38"
        strokeDasharray="2 6"
        opacity=".32"
      />
      <g strokeWidth="2">
        <rect x="22" y="24" width="82" height="54" rx="6" fill="var(--card)" />
        <rect
          x="28"
          y="30"
          width="70"
          height="41"
          rx="2"
          fill="currentColor"
          opacity=".14"
          stroke="none"
        />
        <path d="M56 78v10m14-10v10M46 89h34" />
        <path d="M75 41H51v17h10m-1-8h14v11H60z" opacity=".8" />
        <rect x="141" y="40" width="72" height="46" rx="5" fill="var(--card)" />
        <rect
          x="147"
          y="46"
          width="60"
          height="35"
          rx="2"
          fill="currentColor"
          opacity=".26"
          stroke="none"
        />
        <path d="m141 86-9 7h90l-9-7z" fill="var(--card)" />
        <path d="M106 53h33" strokeDasharray="2 4" />
        <circle cx="122" cy="53" r="10" fill="var(--primary)" />
        <path d="M117 53h10m-4-4 4 4-4 4" stroke="var(--primary-foreground)" />
      </g>
    </svg>
  );
}
