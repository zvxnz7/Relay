import { MonitorPlay } from "lucide-react";
import { PageHeader } from "@/components/layout/page-header";
import { EmptyState } from "@/components/empty-state";
import { Button } from "@/components/ui/button";
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "@/components/ui/tooltip";

/**
 * Remote Desktop: the home for active streaming sessions. Empty until a
 * device is paired and the streaming milestone lands.
 */
export function RemoteDesktopPage() {
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Remote Desktop"
        description="Stream and control paired computers."
        actions={
          <TooltipProvider>
            <Tooltip>
              <TooltipTrigger asChild>
                <Button disabled>
                  <MonitorPlay aria-hidden />
                  New session
                </Button>
              </TooltipTrigger>
              <TooltipContent>Requires a paired device</TooltipContent>
            </Tooltip>
          </TooltipProvider>
        }
      />
      <EmptyState
        icon={MonitorPlay}
        title="No active session"
        description="Sessions start from a paired device. Once a computer is paired, its desktop streams here with hardware-accelerated video and seamless keyboard and mouse redirection."
      />
    </div>
  );
}
