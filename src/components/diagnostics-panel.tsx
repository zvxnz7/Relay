import { useState } from "react";
import { useTheme } from "next-themes";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { useLocale } from "@/hooks/use-locale";
import { diagnosticReport } from "@/lib/diagnostics";
import { errorMessage, fetchAppInfo, fetchNativeReport } from "@/lib/tauri";

export function DiagnosticsPanel() {
  const { locale, t } = useLocale();
  const { theme } = useTheme();
  const [report, setReport] = useState("");
  const [failure, setFailure] = useState("");
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  async function create() {
    setBusy(true);
    setFailure("");
    setMessage("");
    setReport("");
    try {
      const [info, native] = await Promise.all([
        fetchAppInfo(),
        fetchNativeReport(),
      ]);
      setReport(diagnosticReport(info, native, locale, theme));
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }
  async function copy() {
    try {
      await navigator.clipboard.writeText(report);
      setFailure("");
      setMessage(t("Report copied."));
    } catch {
      setFailure("Clipboard unavailable. Select and copy the report below.");
      setMessage("");
    }
  }
  return (
    <Card>
      <CardHeader>
        <CardTitle role="heading" aria-level={2}>
          {t("Diagnostics")}
        </CardTitle>
        <CardDescription>
          {t(
            "Create a local report without device identities, addresses, file names or clipboard contents.",
          )}
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        <Button variant="outline" disabled={busy} onClick={() => void create()}>
          {t("Create diagnostic report")}
        </Button>
        <p className="text-xs text-muted-foreground">
          {t(
            "No data is sent automatically. Review the report before sharing.",
          )}
        </p>
        {report && (
          <>
            <label className="block space-y-1 text-sm">
              <span>{t("Diagnostic report")}</span>
              <textarea
                className="min-h-40 w-full rounded-md border bg-background p-2 font-mono text-xs"
                readOnly
                value={report}
                onFocus={(event) => event.currentTarget.select()}
              />
            </label>
            <Button variant="outline" onClick={() => void copy()}>
              {t("Copy report")}
            </Button>
          </>
        )}
        {failure && (
          <p role="alert" className="text-sm text-destructive">
            {t(failure)}
          </p>
        )}
        {message && (
          <p role="status" className="text-sm">
            {message}
          </p>
        )}
      </CardContent>
    </Card>
  );
}
