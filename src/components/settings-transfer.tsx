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
import {
  exportSettings,
  importSettings,
  type PortableSettings,
} from "@/lib/settings-transfer";
import { errorMessage } from "@/lib/tauri";

export function SettingsTransfer() {
  const { theme, setTheme } = useTheme();
  const { locale, setLocale, t } = useLocale();
  const [exported, setExported] = useState("");
  const [input, setInput] = useState("");
  const [preview, setPreview] = useState<PortableSettings>();
  const [message, setMessage] = useState("");
  const [failure, setFailure] = useState("");

  function review() {
    setPreview(undefined);
    setFailure("");
    setMessage("");
    try {
      setPreview(importSettings(input));
    } catch (error) {
      setFailure(errorMessage(error));
    }
  }
  function apply() {
    if (!preview) return;
    try {
      setLocale(preview.locale);
      setTheme(preview.theme);
      setPreview(undefined);
      setInput("");
      setFailure("");
      setMessage(t("Settings imported."));
    } catch (error) {
      setFailure(errorMessage(error));
    }
  }
  async function loadFile(file: File | undefined) {
    if (!file) return;
    setPreview(undefined);
    setMessage("");
    setFailure("");
    if (file.size > 4096) {
      setFailure("Settings file exceeds 4 KiB.");
      return;
    }
    try {
      setInput(await file.text());
    } catch (error) {
      setFailure(errorMessage(error));
    }
  }
  return (
    <Card>
      <CardHeader>
        <CardTitle>{t("Import and export")}</CardTitle>
        <CardDescription>
          {t(
            "Transfer appearance and language preferences between installations.",
          )}
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        <p className="text-xs text-muted-foreground">
          {t(
            "Only theme and language are included. Pairings, credentials, permissions and connection settings stay on this computer.",
          )}
        </p>
        <Button
          variant="outline"
          onClick={() => {
            setExported(exportSettings(theme, locale));
            setFailure("");
            setMessage("");
          }}
        >
          {t("Export settings")}
        </Button>
        {exported && (
          <label className="block space-y-1 text-sm">
            <span>{t("Settings JSON")}</span>
            <textarea
              className="min-h-24 w-full rounded-md border bg-background p-2 font-mono text-xs"
              readOnly
              value={exported}
              onFocus={(event) => event.currentTarget.select()}
            />
          </label>
        )}
        <label className="block space-y-1 text-sm">
          <span>{t("Paste settings JSON")}</span>
          <textarea
            className="min-h-24 w-full rounded-md border bg-background p-2 font-mono text-xs"
            value={input}
            maxLength={4096}
            onChange={(event) => {
              setInput(event.target.value);
              setPreview(undefined);
              setMessage("");
            }}
          />
        </label>
        <label className="block space-y-1 text-sm">
          <span>{t("Or choose a JSON file")}</span>
          <input
            type="file"
            accept=".json,application/json"
            className="block w-full text-xs"
            onChange={(event) => {
              void loadFile(event.target.files?.[0]);
              event.currentTarget.value = "";
            }}
          />
        </label>
        <Button variant="outline" disabled={!input.trim()} onClick={review}>
          {t("Review import")}
        </Button>
        {preview && (
          <div className="space-y-2 rounded-md border p-3 text-sm">
            <p>
              {t("Theme")} ·{" "}
              {t(preview.theme[0]!.toUpperCase() + preview.theme.slice(1))} /
              {t("Language")} ·{" "}
              {t(preview.locale === "en" ? "English" : "Polish")}
            </p>
            <Button onClick={apply}>{t("Apply imported settings")}</Button>{" "}
            <Button variant="ghost" onClick={() => setPreview(undefined)}>
              {t("Cancel")}
            </Button>
          </div>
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
