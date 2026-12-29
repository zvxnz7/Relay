import { Localized } from "@/components/localized";
import { useState } from "react";
import { Link } from "react-router-dom";
import { useLocale } from "@/hooks/use-locale";
import { relayId } from "@/lib/device-id";
import { MonitorUp } from "lucide-react";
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
  const { t } = useLocale();
  const displays = useSessionDisplays();
  const { live, error } = useSession();
  const devices = useDevices();
  const [selectedId, select] = useState("");
  const items = displays.status === "ready" ? displays.data : [];
  const selected = items.find((d) => d.id === selectedId) ?? items[0];
  const assigned = live
    .filter((s) => !s.host && s.id.startsWith("view:"))
    .map((s) => s.id.slice(5));
  const session = selected && live.find((s) => s.id === `view:${selected.id}`);
  const device =
    session && devices.status === "ready"
      ? devices.data.find((d) => d.deviceId === session.peer)
      : undefined;
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader title="Displays" />
      {error && (
        <p role="alert" className="px-6 pt-4 text-sm text-destructive">
          {error}
        </p>
      )}
      <div className="grid items-start gap-4 p-6 lg:grid-cols-[minmax(0,2fr)_minmax(260px,1fr)]">
        <Card>
          <CardHeader>
            <CardTitle>
              <Localized text={"Display arrangement"} />
            </CardTitle>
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
                {items.length > 1 && (
                  <div className="flex flex-wrap gap-2">
                    {items.map((d, index) => (
                      <Button
                        key={d.id}
                        type="button"
                        size="sm"
                        variant={selected?.id === d.id ? "secondary" : "ghost"}
                        aria-pressed={selected?.id === d.id}
                        onClick={() => select(d.id)}
                        className="max-w-full"
                      >
                        <span className="truncate">
                          {index + 1} · {d.label}
                        </span>
                        {assigned.includes(d.id) && (
                          <span className="text-xs text-primary">
                            {t("Remote")}
                          </span>
                        )}
                      </Button>
                    ))}
                  </div>
                )}{" "}
              </>
            )}
          </CardContent>
        </Card>
        {selected && (
          <Card>
            <CardHeader>
              <CardTitle>{selected.label}</CardTitle>
              <CardDescription>
                {t(session ? "Remote desktop assigned" : "Local display")}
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
                    {device?.name ?? relayId(session.peer)}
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
                  {t(session ? "Manage session" : "Assign remote desktop")}
                </Link>
              </Button>
            </CardContent>
          </Card>
        )}
      </div>
    </div>
  );
}
