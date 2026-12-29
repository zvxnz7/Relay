import { useLocale } from "@/hooks/use-locale";
import { useDevices } from "@/hooks/use-devices";
import { relayId } from "@/lib/device-id";
import {
  Card,
  CardHeader,
  CardTitle,
  CardDescription,
  CardContent,
} from "@/components/ui/card";
import { Clipboard } from "lucide-react";
import { Link } from "react-router-dom";
import { PageHeader } from "@/components/layout/page-header";
import { EmptyState } from "@/components/empty-state";
import { Button } from "@/components/ui/button";
import { useSession } from "@/hooks/use-session";
export function ClipboardPage() {
  const { t } = useLocale();
  const { live, error } = useSession();
  const devices = useDevices();
  const sharing = live.filter(
    (session) => session.phase === "connected" && session.clipboard,
  );
  const action = (
    <Button asChild variant="outline">
      <Link to="/remote-desktop">{t("Remote Desktop")}</Link>
    </Button>
  );
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader title="Clipboard" />
      {error && (
        <p role="alert" className="px-6 pt-4 text-sm text-destructive">
          {error}
        </p>
      )}
      {!sharing.length ? (
        <EmptyState
          icon={Clipboard}
          title={t("Clipboard sync is off")}
          description={t(
            "Enable Shared clipboard on both computers before connecting. Copied files require a separate grant. Relay keeps no clipboard history.",
          )}
          action={action}
        />
      ) : (
        <div className="max-w-3xl p-6">
          <Card>
            <CardHeader>
              <CardTitle>{t("Clipboard sync enabled")}</CardTitle>
              <CardDescription>
                {t(
                  "New text and images up to 4 MiB sync in both directions. End the session to stop sharing.",
                )}
              </CardDescription>
            </CardHeader>
            <CardContent>
              <ul className="mb-4 divide-y divide-border/60">
                {sharing.map((session) => {
                  const device =
                    devices.status === "ready"
                      ? devices.data.find((d) => d.deviceId === session.peer)
                      : undefined;
                  return (
                    <li
                      key={session.id}
                      className="flex flex-wrap items-center justify-between gap-2 py-3 text-sm"
                    >
                      <span className="font-medium">
                        {device?.name ?? relayId(session.peer)}
                      </span>
                      <span className="text-xs text-muted-foreground">
                        {t(
                          session.clipboardFiles
                            ? "Copied regular files also sync to Relay Inbox."
                            : "Copied files are off.",
                        )}
                      </span>
                    </li>
                  );
                })}
              </ul>
              {action}
            </CardContent>
          </Card>
        </div>
      )}
    </div>
  );
}
