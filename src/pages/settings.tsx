import { Localized } from "@/components/localized";
import { useState } from "react";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Button } from "@/components/ui/button";
import {
  errorMessage,
  fetchNativeReport,
  type NativeReport,
} from "@/lib/tauri";

import { PageHeader } from "@/components/layout/page-header";
import { DetailRow } from "@/components/detail-row";
import { ThemePicker } from "@/components/theme-picker";
import { BackgroundPanel } from "@/components/background-panel";
import { UpdatePanel } from "@/components/update-panel";
import { LanguagePicker } from "@/components/language-picker";
import { SettingsTransfer } from "@/components/settings-transfer";
import { DiagnosticsPanel } from "@/components/diagnostics-panel";
import { useLocale } from "@/hooks/use-locale";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";
import { useAppInfo } from "@/hooks/use-app-info";
import { osDisplayName } from "@/lib/format";

type CheckState =
  | { status: "idle" | "loading" }
  | { status: "ready"; data: NativeReport }
  | { status: "error"; message: string };

function NativeCheck() {
  const [state, setState] = useState<CheckState>({ status: "idle" });
  async function check() {
    setState({ status: "loading" });
    try {
      setState({ status: "ready", data: await fetchNativeReport() });
    } catch (error) {
      setState({ status: "error", message: errorMessage(error) });
    }
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle role="heading" aria-level={2}>
          <Localized text={"Local compatibility"} />
        </CardTitle>
        <CardDescription>
          <Localized
            text={
              "Check display layout and transfer limits without capturing your screen or reading your clipboard."
            }
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        <Button
          variant="outline"
          size="sm"
          disabled={state.status === "loading"}
          onClick={check}
        >
          {state.status === "loading" ? (
            <Localized text={"Checking…"} />
          ) : (
            <Localized text={"Check this computer"} />
          )}
        </Button>
        <div aria-live="polite">
          {state.status === "error" && (
            <p role="alert" className="text-sm text-destructive">
              {state.message}
            </p>
          )}
          {state.status === "ready" && (
            <div className="divide-y divide-border/60">
              <DetailRow label="Displays with valid geometry">
                {state.data.displays}
              </DetailRow>
              <DetailRow label="Maximum file chunk">
                {state.data.fileChunkBytes / 1048576} MiB
              </DetailRow>
              <DetailRow label="Clipboard payload limit">
                {state.data.clipboardBytes / 1048576} MiB
              </DetailRow>
            </div>
          )}
        </div>
      </CardContent>
    </Card>
  );
}

function AboutSection() {
  const { t } = useLocale();
  const state = useAppInfo();

  if (state.status === "loading") {
    return (
      <div
        role="status"
        className="space-y-2.5"
        aria-label={t("Loading application information")}
      >
        <Skeleton className="h-4 w-full" />
        <Skeleton className="h-4 w-3/5" />
      </div>
    );
  }

  if (state.status === "error") {
    return (
      <div className="space-y-1 text-[13px]">
        <p className="text-muted-foreground">
          <Localized text={"Application information is unavailable."} />
        </p>
        <p className="text-xs text-muted-foreground/80">{state.message}</p>
      </div>
    );
  }

  const { data } = state;
  return (
    <div className="divide-y divide-border/60">
      <DetailRow label="Application">{data.name}</DetailRow>
      <DetailRow label="Version">v{data.version}</DetailRow>
      <DetailRow label="Hostname">{data.hostname}</DetailRow>
      <DetailRow label="Platform">
        {osDisplayName(data.os)} · {data.arch}
      </DetailRow>
      <DetailRow label="Media runtime">FFmpeg · LGPLv3+</DetailRow>
    </div>
  );
}

export function SettingsPage() {
  const { t } = useLocale();
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader title="Settings" />
      <Tabs defaultValue="general" className="max-w-3xl gap-4 p-6">
        <div className="overflow-x-auto">
          <TabsList aria-label={t("Settings")}>
            <TabsTrigger value="general">{t("General")}</TabsTrigger>
            <TabsTrigger value="updates">
              {t("Application updates")}
            </TabsTrigger>
            <TabsTrigger value="transfer">{t("Import and export")}</TabsTrigger>
            <TabsTrigger value="diagnostics">{t("Diagnostics")}</TabsTrigger>
          </TabsList>
        </div>
        <TabsContent value="general" className="space-y-4">
          <Card>
            <CardContent className="divide-y divide-border/60">
              <div className="flex flex-wrap items-center justify-between gap-3 pb-4">
                <CardTitle role="heading" aria-level={2}>
                  {t("Appearance")}
                </CardTitle>
                <ThemePicker />
              </div>
              <div className="flex flex-wrap items-center justify-between gap-3 pt-4">
                <CardTitle role="heading" aria-level={2}>
                  {t("Language")}
                </CardTitle>
                <LanguagePicker />
              </div>
            </CardContent>
          </Card>
          <BackgroundPanel />
        </TabsContent>
        <TabsContent
          value="updates"
          forceMount
          className="data-[state=inactive]:hidden"
        >
          <UpdatePanel />
        </TabsContent>
        <TabsContent value="transfer">
          <SettingsTransfer />
        </TabsContent>
        <TabsContent value="diagnostics" className="space-y-4">
          <Card>
            <CardHeader>
              <CardTitle role="heading" aria-level={2}>
                {t("About")}
              </CardTitle>
            </CardHeader>
            <CardContent>
              <AboutSection />
            </CardContent>
          </Card>
          <NativeCheck />
          <DiagnosticsPanel />
        </TabsContent>
      </Tabs>
    </div>
  );
}
