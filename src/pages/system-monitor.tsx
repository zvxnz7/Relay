import { Activity } from "lucide-react";
import { PageHeader } from "@/components/layout/page-header";
import { EmptyState } from "@/components/empty-state";

/**
 * System Monitor: live metrics for local and remote machines. Empty until
 * the monitoring milestone.
 */
export function SystemMonitorPage() {
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="System Monitor"
        description="CPU, memory, disk, temperature and network for every machine."
      />
      <EmptyState
        icon={Activity}
        title="No metrics streaming"
        description="CPU, RAM, disk, temperature and network metrics for this machine and paired devices arrive with the monitoring milestone."
      />
    </div>
  );
}
