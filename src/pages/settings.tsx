import { Info } from "lucide-react";
import { PageHeader } from "@/components/layout/page-header";
import { DetailRow } from "@/components/detail-row";
import { ThemePicker } from "@/components/theme-picker";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { useAppInfo } from "@/hooks/use-app-info";
import { osDisplayName } from "@/lib/format";

function AboutSection() {
  const state = useAppInfo();

  if (state.status === "loading") {
    return (
      <div className="space-y-2.5" aria-label="Loading application information">
        <Skeleton className="h-4 w-full" />
        <Skeleton className="h-4 w-3/5" />
      </div>
    );
  }

  if (state.status === "error") {
    return (
      <div className="space-y-1 text-[13px]">
        <p className="text-muted-foreground">
          Application information is unavailable.
        </p>
        <p className="text-xs text-muted-foreground/80">{state.message}</p>
      </div>
    );
  }

  const { data } = state;
  return (
    <div className="divide-y divide-border/60">
      <DetailRow label="Application">{data.name}</DetailRow>
      <DetailRow label="Version">v{data.version}</DetailRow>
      <DetailRow label="Hostname">{data.hostname}</DetailRow>
      <DetailRow label="Platform">
        {osDisplayName(data.os)} · {data.arch}
      </DetailRow>
    </div>
  );
}

/**
 * Settings: working preferences (appearance) and real application
 * information. Further settings appear with their milestones.
 */
export function SettingsPage() {
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Settings"
        description="Application preferences and information."
      />
      <div className="max-w-2xl space-y-4 p-6">
        <Card>
          <CardHeader>
            <CardTitle>Appearance</CardTitle>
            <CardDescription>
              Choose how Relay looks on this machine.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            <ThemePicker />
            <p className="text-xs text-muted-foreground/80">
              The system option follows your operating system colour scheme.
              Your choice is stored locally on this machine.
            </p>
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>About</CardTitle>
            <CardDescription>Relay and the machine it runs on.</CardDescription>
          </CardHeader>
          <CardContent>
            <AboutSection />
          </CardContent>
        </Card>

        <p className="flex items-center gap-1.5 text-xs text-muted-foreground/80">
          <Info className="size-3.5" aria-hidden />
          Pairing, shortcuts, monitoring and power settings appear here as their
          milestones land.
        </p>
      </div>
    </div>
  );
}
