import { Localized } from "@/components/localized";
import { Link } from "react-router-dom";
import { FileQuestion } from "lucide-react";
import { PageHeader } from "@/components/layout/page-header";
import { EmptyState } from "@/components/empty-state";
import { Button } from "@/components/ui/button";

/** Catch-all route: unknown paths inside the application. */
export function NotFoundPage() {
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader title="Not found" description="This page doesn't exist." />
      <EmptyState
        icon={FileQuestion}
        title="Page not found"
        description="The page you tried to open doesn't exist in Relay."
        action={
          <Button asChild>
            <Link to="/overview">
              <Localized text={"Back to Overview"} />
            </Link>
          </Button>
        }
      />
    </div>
  );
}
