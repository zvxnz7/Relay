import { Localized } from "@/components/localized";
import { Clipboard } from "lucide-react";
import { Link } from "react-router-dom";
import { PageHeader } from "@/components/layout/page-header";
import { EmptyState } from "@/components/empty-state";
import { Button } from "@/components/ui/button";
import { useSession } from "@/hooks/use-session";
export function ClipboardPage() {
  const { session: s } = useSession();

  return (
    <div className="flex min-h-full flex-col">
      <PageHeader title="Clipboard" />
      <EmptyState
        icon={Clipboard}
        title={
          s?.clipboard ? "Clipboard sync enabled" : "Clipboard sync is off"
        }
        description={
          s?.clipboard
            ? `New text and images up to 4 MiB sync in both directions. ${s.clipboardFiles ? "Copied regular files also sync to Relay Inbox." : "Copied files are off."} End the session to stop sharing.`
            : "Enable Shared clipboard on both computers before connecting. Copied files require a separate grant. Relay keeps no clipboard history."
        }
        action={
          <Button asChild>
            <Link to="/remote-desktop">
              <Localized text={"Remote Desktop"} />
            </Link>
          </Button>
        }
      />
    </div>
  );
}
