import { useSession } from "@/hooks/use-session";
import { useDevices } from "@/hooks/use-devices";
import {
  CircleCheck,
  CircleDashed,
  MonitorSmartphone,
  Radio,
} from "lucide-react";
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

interface Milestone {
  name: string;
  detail: string;
  done: boolean;
}

/** Honest project status shown on the Overview page. */
const MILESTONES: Milestone[] = [
  {
    name: "Foundation",
    detail: "Application shell, navigation, design system, docs",
    done: true,
  },
  {
    name: "Device pairing",
    detail: "Discovery, saved trust and encrypted QUIC transport",
    done: true,
  },
  {
    name: "Remote desktop",
    detail: "Hardware-accelerated streaming, input redirection, monitors",
    done: true,
  },
  {
    name: "Files & clipboard",
    detail: "Scoped libraries, file transfers and opt-in clipboard sync",
    done: true,
  },
  {
    name: "Monitoring & power",
    detail: "System metrics, remote terminal, shutdown / restart / Wake-on-LAN",
    done: true,
  },
  {
    name: "Daily use",
    detail: "Windows shortcuts, bounded recovery and desktop packages",
    done: true,
  },
];

function MachineInfo() {
  const state = useAppInfo();

  if (state.status === "loading") {
    return (
      <div className="space-y-2.5" aria-label="Loading machine information">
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
          Machine information is unavailable.
        </p>
        <p className="text-xs text-muted-foreground/80">{state.message}</p>
        <p className="text-xs text-muted-foreground/80">
          Start Relay with <code className="font-mono">npm run tauri dev</code>{" "}
          to load real host data.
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
  const { session } = useSession();
  const devices = useDevices();
  const count = session?.phase === "connected" ? 1 : 0;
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
            <CardTitle>This machine</CardTitle>
            <CardDescription>The computer Relay runs on.</CardDescription>
          </CardHeader>
          <CardContent>
            <MachineInfo />
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>Devices</CardTitle>
            <CardDescription>Computers paired with Relay.</CardDescription>
          </CardHeader>
          <CardContent>
            <div className="flex items-baseline gap-2">
              <span className="text-3xl font-semibold tracking-tight">
                {paired ?? "—"}
              </span>
              <Badge variant="secondary" className="translate-y-[-2px]">
                <Radio className="size-3" aria-hidden />
                Saved trust
              </Badge>
            </div>
            <p className="mt-3 text-[13px] leading-relaxed text-muted-foreground">
              {devices.status === "error"
                ? devices.message
                : "Manage discovery and trusted computers in Devices."}
            </p>
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>Sessions</CardTitle>
            <CardDescription>Active remote desktop sessions.</CardDescription>
          </CardHeader>
          <CardContent>
            <div className="flex items-baseline gap-2">
              <span className="text-3xl font-semibold tracking-tight">
                {count}
              </span>
              <span className="text-[13px] text-muted-foreground">active</span>
            </div>
            <p className="mt-3 text-[13px] leading-relaxed text-muted-foreground">
              {session?.detail ||
                "Open Remote Desktop to connect or share this computer."}
            </p>
          </CardContent>
        </Card>

        <Card className="lg:col-span-3">
          <CardHeader>
            <CardTitle>Milestones</CardTitle>
            <CardDescription>
              What has been built and what comes next.
            </CardDescription>
          </CardHeader>
          <CardContent>
            <ul className="divide-y divide-border/60">
              {MILESTONES.map((milestone) => (
                <li
                  key={milestone.name}
                  className="flex items-center gap-3 py-2.5"
                >
                  {milestone.done ? (
                    <CircleCheck
                      className="size-4 shrink-0 text-success"
                      aria-hidden
                    />
                  ) : (
                    <CircleDashed
                      className="size-4 shrink-0 text-muted-foreground/60"
                      aria-hidden
                    />
                  )}
                  <div className="min-w-0 flex-1">
                    <p className="text-[13px] font-medium">{milestone.name}</p>
                    <p className="truncate text-xs text-muted-foreground">
                      {milestone.detail}
                    </p>
                  </div>
                  <Badge
                    variant={milestone.done ? "secondary" : "outline"}
                    className="shrink-0 text-[10px]"
                  >
                    {milestone.done ? "Available" : "Planned"}
                  </Badge>
                </li>
              ))}
            </ul>
            <p className="mt-3 flex items-center gap-1.5 text-xs text-muted-foreground/80">
              <MonitorSmartphone className="size-3.5" aria-hidden />
              See docs/ROADMAP.md for the full delivery plan.
            </p>
          </CardContent>
        </Card>
      </div>
    </div>
  );
}
