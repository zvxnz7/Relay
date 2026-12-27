import { useSession } from "@/hooks/use-session";
import { useDevices } from "@/hooks/use-devices";
import { Radio } from "lucide-react";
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
  const { session, live } = useSession();
  const devices = useDevices();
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
            <CardTitle>Getting connected</CardTitle>
            <CardDescription>
              Connect two computers you trust in three steps.
            </CardDescription>
          </CardHeader>
          <CardContent>
            <ol className="divide-y divide-border/60">
              {[
                {
                  title: "Start the host",
                  detail:
                    "On the other computer, open Devices and start hosting.",
                  to: "/devices",
                  action: "Open Devices",
                },
                {
                  title: "Pair both computers",
                  detail:
                    "Add the host address and compare the code on both screens before approving.",
                  to: "/devices",
                  action: "Review devices",
                },
                {
                  title: "Share a desktop",
                  detail:
                    "Choose the display and permissions on each computer, then start the session.",
                  to: "/remote-desktop",
                  action: "Open Remote Desktop",
                },
              ].map((step, index) => (
                <li key={step.title} className="flex items-center gap-3 py-2.5">
                  <span className="flex size-6 shrink-0 items-center justify-center rounded-full bg-muted text-xs font-medium">
                    {index + 1}
                  </span>
                  <div className="min-w-0 flex-1">
                    <p className="text-[13px] font-medium">{step.title}</p>
                    <p className="text-xs text-muted-foreground">
                      {step.detail}
                    </p>
                  </div>
                  <Button asChild size="sm" variant="outline">
                    <Link to={step.to}>{step.action}</Link>
                  </Button>
                </li>
              ))}
            </ol>
          </CardContent>
        </Card>
      </div>
    </div>
  );
}
