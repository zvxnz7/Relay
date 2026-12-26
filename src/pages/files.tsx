import { FolderOpen } from "lucide-react";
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
 * Files: remote file explorer and transfer queue. Empty until the file
 * transfer milestone.
 */
export function FilesPage() {
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Files"
        description="Remote file explorer and transfer queue."
        actions={
          <TooltipProvider>
            <Tooltip>
              <TooltipTrigger asChild>
                <Button disabled>
                  <FolderOpen aria-hidden />
                  Open explorer
                </Button>
              </TooltipTrigger>
              <TooltipContent>
                Available with the file transfer milestone
              </TooltipContent>
            </Tooltip>
          </TooltipProvider>
        }
      />
      <EmptyState
        icon={FolderOpen}
        title="No transfers yet"
        description="Drag-and-drop transfers, the remote file explorer and shared file libraries arrive with the file transfer milestone."
      />
    </div>
  );
}
