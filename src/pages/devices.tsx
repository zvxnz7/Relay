import { Radar } from "lucide-react";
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
 * Devices: the list of paired computers. Empty until the discovery and
 * pairing milestone; the scan action is honestly disabled.
 */
export function DevicesPage() {
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Devices"
        description="Computers and servers paired with Relay."
        actions={
          <TooltipProvider>
            <Tooltip>
              <TooltipTrigger asChild>
                <Button disabled>
                  <Radar aria-hidden />
                  Scan network
                </Button>
              </TooltipTrigger>
              <TooltipContent>
                Available with the discovery milestone
              </TooltipContent>
            </Tooltip>
          </TooltipProvider>
        }
      />
      <EmptyState
        icon={Radar}
        title="No devices paired"
        description="Relay hasn't discovered or paired any computers yet. Automatic network discovery and authenticated pairing arrive in the next milestone."
      />
    </div>
  );
}
