import { Localized } from "@/components/localized";
import { useState } from "react";
import { Link } from "react-router-dom";
import { Monitor, MonitorUp } from "lucide-react";
import { DisplayLayout } from "@/components/display-layout";
import { PageHeader } from "@/components/layout/page-header";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { DetailRow } from "@/components/detail-row";
import { useSession, useSessionDisplays } from "@/hooks/use-session";
import { useDevices } from "@/hooks/use-devices";
import { formatResolution } from "@/lib/format";

/** Select a physical display and assign a paired desktop to it. */
export function DisplaysPage() {
  const displays = useSessionDisplays();
  const { live } = useSession();
  const devices = useDevices();
  const [selectedId, select] = useState("");
  const items = displays.status === "ready" ? displays.data : [];
  const selected = items.find((d) => d.id === selectedId) ?? items[0];
  const assigned = live.filter((s) => !s.host).map((s) => s.id.slice(5));
  const session = selected && live.find((s) => s.id === `view:${selected.id}`);
  const device =
    session && devices.status === "ready"
      ? devices.data.find((d) => d.deviceId === session.peer)
      : undefined;
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Displays"
        description="Physical displays and remote desktop assignments."
      />
      <div className="grid items-start gap-4 p-6 lg:grid-cols-[minmax(0,2fr)_minmax(260px,1fr)]">
        <Card>
          <CardHeader>
            <CardTitle>
              <Localized text={"Display arrangement"} />
            </CardTitle>
            <CardDescription>
              <Localized
                text={
                  "Select a display to inspect or assign a remote desktop. The arrangement follows the operating system."
                }
              />
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            {displays.status === "loading" && (
              <p>
                <Localized text={"Reading displays…"} />
              </p>
            )}
            {displays.status === "error" && (
              <p role="alert" className="text-sm text-destructive">
                {displays.message}
              </p>
            )}
            {displays.status === "ready" && (
              <>
                <DisplayLayout
                  displays={items}
                  selected={selected?.id ?? ""}
                  onSelect={select}
                  assigned={assigned}
                />
                <div className="space-y-1">
                  {items.map((d, index) => (
                    <Button
                      key={d.id}
                      type="button"
                      variant={selected?.id === d.id ? "secondary" : "ghost"}
                      className="w-full justify-start"
                      onClick={() => select(d.id)}
                    >
                      <Monitor className="size-4" aria-hidden />
                      {index + 1} · {d.label}
                      <span className="ml-auto text-xs text-muted-foreground">
                        {assigned.includes(d.id) ? (
                          <Localized text={"Remote"} />
                        ) : (
                          <Localized text={"Local"} />
                        )}
                      </span>
                    </Button>
                  ))}
                </div>
              </>
            )}
          </CardContent>
        </Card>
        {selected && (
          <Card>
            <CardHeader>
              <CardTitle>{selected.label}</CardTitle>
              <CardDescription>
                {session ? "Remote desktop assigned" : "Local display"}
              </CardDescription>
            </CardHeader>
            <CardContent className="space-y-4">
              <div className="divide-y divide-border/60">
                <DetailRow label="Resolution">
                  {formatResolution(selected.width, selected.height)}
                </DetailRow>
                <DetailRow label="Position">
                  {selected.x}, {selected.y}
                </DetailRow>
                {session && (
                  <DetailRow label="Computer">
                    {device?.name ?? session.peer.slice(0, 12)}
                  </DetailRow>
                )}
              </div>
              <Button asChild className="w-full">
                <Link
                  to={
                    session
                      ? "/remote-desktop"
                      : `/remote-desktop?display=${encodeURIComponent(selected.id)}`
                  }
                >
                  <MonitorUp className="size-4" aria-hidden />
                  {session ? "Manage session" : "Assign remote desktop"}
                </Link>
              </Button>
            </CardContent>
          </Card>
        )}
      </div>
    </div>
  );
}
