import { Link } from "react-router-dom";
import { Monitor, MonitorUp } from "lucide-react";
import { PageHeader } from "@/components/layout/page-header";
import { EmptyState } from "@/components/empty-state";
import { DetailRow } from "@/components/detail-row";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { useMonitors } from "@/hooks/use-monitors";
import { formatResolution } from "@/lib/format";

/**
 * Displays: the real physical monitor arrangement of this machine, read
 * from the Tauri window API. Remote-desktop assignment lands with the
 * streaming milestone.
 */
export function DisplaysPage() {
  const state = useMonitors();

  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Displays"
        description="Physical monitor arrangement on this machine."
      />

      <div className="flex-1 space-y-4 p-6">
        {state.status === "loading" ? (
          <div
            className="grid gap-4 sm:grid-cols-2"
            aria-label="Loading monitors"
          >
            <Card>
              <CardHeader>
                <CardTitle>
                  <Skeleton className="h-4 w-28" />
                </CardTitle>
              </CardHeader>
              <CardContent className="space-y-2">
                <Skeleton className="h-4 w-full" />
                <Skeleton className="h-4 w-2/3" />
              </CardContent>
            </Card>
            <Card>
              <CardHeader>
                <CardTitle>
                  <Skeleton className="h-4 w-28" />
                </CardTitle>
              </CardHeader>
              <CardContent className="space-y-2">
                <Skeleton className="h-4 w-full" />
                <Skeleton className="h-4 w-2/3" />
              </CardContent>
            </Card>
          </div>
        ) : state.status === "error" ? (
          <Card>
            <CardHeader>
              <CardTitle>Monitors unavailable</CardTitle>
              <CardDescription>
                Relay could not read the monitor layout.
              </CardDescription>
            </CardHeader>
            <CardContent>
              <p className="text-[13px] text-muted-foreground">
                {state.message}
              </p>
              <p className="mt-1 text-xs text-muted-foreground/80">
                Monitor information requires the Relay desktop runtime (
                <code className="font-mono">npm run tauri dev</code>).
              </p>
            </CardContent>
          </Card>
        ) : state.data.length === 0 ? (
          <EmptyState
            icon={Monitor}
            title="No monitors detected"
            description="Relay could not find any attached displays on this machine."
          />
        ) : (
          <>
            <div className="grid gap-4 sm:grid-cols-2">
              {state.data.map((monitor, index) => (
                <Card key={index}>
                  <CardHeader>
                    <CardTitle>
                      {monitor.name || `Monitor ${index + 1}`}
                    </CardTitle>
                    <CardDescription>
                      Connected display {index + 1} of {state.data.length}
                    </CardDescription>
                  </CardHeader>
                  <CardContent>
                    <div className="divide-y divide-border/60">
                      <DetailRow label="Resolution">
                        {formatResolution(
                          monitor.size.width,
                          monitor.size.height,
                        )}
                      </DetailRow>
                      <DetailRow label="Scale">
                        {monitor.scaleFactor.toFixed(2)}×
                      </DetailRow>
                      <DetailRow label="Position">
                        {monitor.position.x}, {monitor.position.y}
                      </DetailRow>
                    </div>
                  </CardContent>
                </Card>
              ))}
            </div>
            <p className="flex items-center gap-1.5 text-xs text-muted-foreground/80">
              <MonitorUp className="size-3.5" aria-hidden />
              <Link
                className="text-primary hover:underline"
                to="/remote-desktop"
              >
                Assign a session to a physical display in Remote Desktop
              </Link>
            </p>
          </>
        )}
      </div>
    </div>
  );
}
