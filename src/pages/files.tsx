import { useState } from "react";
import { Input } from "@/components/ui/input";
import {
  Card,
  CardTitle,
  CardDescription,
  CardHeader,
  CardContent,
} from "@/components/ui/card";
import { FolderOpen } from "lucide-react";
import { Link } from "react-router-dom";
import { PageHeader } from "@/components/layout/page-header";
import { EmptyState } from "@/components/empty-state";
import { Button } from "@/components/ui/button";
import { useSession } from "@/hooks/use-session";
export function FilesPage() {
  const { session: s, busy, error, run } = useSession();
  const [path, setPath] = useState("");
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader title="Files" />
      {s?.files ? (
        <Card className="m-6 max-w-2xl">
          <CardHeader>
            <CardTitle>Send a file</CardTitle>
            <CardDescription>
              Send one regular file at a time. Files arrive in Relay Inbox under
              the recipient’s home folder with a .download suffix. Verify the
              sender before opening them.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            <Input
              aria-label="Absolute file path"
              placeholder="Absolute file path on this computer"
              value={path}
              onChange={(e) => setPath(e.target.value)}
            />
            <Button
              disabled={!path.trim() || busy}
              onClick={async () => {
                if (
                  await run("session_send_file", {
                    path: path.trim(),
                    id: s.id,
                  })
                )
                  setPath("");
              }}
            >
              Send file
            </Button>
            <p role="status" className="break-all text-sm">
              {error || s.transfer}
            </p>
          </CardContent>
        </Card>
      ) : (
        <EmptyState
          icon={FolderOpen}
          title="File exchange is off"
          description="Both computers must allow file exchange when pairing."
          action={
            <Button asChild>
              <Link to="/remote-desktop">Remote Desktop</Link>
            </Button>
          }
        />
      )}
    </div>
  );
}
