import { Clipboard } from "lucide-react";
import { PageHeader } from "@/components/layout/page-header";
import { EmptyState } from "@/components/empty-state";

/**
 * Clipboard: shared clipboard history across paired devices. Empty until
 * the clipboard milestone.
 */
export function ClipboardPage() {
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Clipboard"
        description="Shared clipboard across paired devices."
      />
      <EmptyState
        icon={Clipboard}
        title="Clipboard history is empty"
        description="Shared clipboard for text, images and files arrives with the clipboard milestone. Copied items will appear here and sync to paired devices."
      />
    </div>
  );
}
