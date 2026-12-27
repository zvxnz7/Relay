import { Monitor } from "lucide-react";
import { Link } from "react-router-dom";
import { PageHeader } from "@/components/layout/page-header";
import { EmptyState } from "@/components/empty-state";
import { Button } from "@/components/ui/button";
import { useSession } from "@/hooks/use-session";
export function DevicesPage() {
  const { session: s, active } = useSession();

  return (
    <div className="flex min-h-full flex-col">
      <PageHeader title="Devices" />
      <EmptyState
        icon={Monitor}
        title={
          s?.phase === "connected" ? "One paired computer" : "No devices paired"
        }
        description={
          active
            ? (s?.peer ?? "")
            : "Pair directly using the other computer’s IP and one-use fingerprint. Trust ends when the session closes."
        }
        action={
          <Button asChild>
            <Link to="/remote-desktop">
              {active ? "Manage session" : "Pair a computer"}
            </Link>
          </Button>
        }
      />
    </div>
  );
}
