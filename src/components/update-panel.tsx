import { Localized } from "@/components/localized";
import { useEffect, useId, useState } from "react";
import { useLocale } from "@/hooks/use-locale";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { errorMessage } from "@/lib/tauri";

interface UpdateStatus {
  configured: boolean;
  reason: string | null;
  automatic: boolean;
  phase: "idle" | "checking" | "downloading" | "ready" | "current" | "error";
  version: string | null;
  failure: string | null;
}

export function UpdatePanel() {
  const id = useId();
  const { t } = useLocale();
  const [status, setStatus] = useState<UpdateStatus>();
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let active = true;
    const subscription = listen<UpdateStatus>(
      "update-status",
      ({ payload }) => {
        if (active) setStatus(payload);
      },
    );
    void subscription.catch((error: unknown) => {
      if (active) setFailure(errorMessage(error));
    });
    void invoke<UpdateStatus>("updates_get").then(
      (value) => {
        if (active) setStatus(value);
      },
      (error: unknown) => {
        if (active) setFailure(errorMessage(error));
      },
    );
    return () => {
      active = false;
      void subscription.then((unsubscribe) => unsubscribe()).catch(() => {});
    };
  }, []);

  async function action(command: string, args?: Record<string, unknown>) {
    setBusy(true);
    setFailure("");
    try {
      if (command === "updates_install") {
        await invoke<void>(command);
      } else {
        setStatus(await invoke<UpdateStatus>(command, args));
      }
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle role="heading" aria-level={2}>
          <Localized text={"Application updates"} />
        </CardTitle>
        <CardDescription>
          <Localized
            text={
              "Download signed releases automatically and install them when you are ready."
            }
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-4">
        {!status && !failure && (
          <p role="status" className="text-sm text-muted-foreground">
            <Localized text={"Loading update settings…"} />
          </p>
        )}
        {status && (
          <>
            <div className="flex items-center justify-between gap-4">
              <div>
                <p id={id + "-automatic-label"} className="text-sm font-medium">
                  <Localized text={"Automatic updates"} />
                </p>
                <p
                  id={id + "-automatic-description"}
                  className="text-xs text-muted-foreground"
                >
                  <Localized
                    text={
                      "Check periodically and verify new releases in the background."
                    }
                  />
                </p>
              </div>
              <Switch
                aria-labelledby={id + "-automatic-label"}
                aria-describedby={id + "-automatic-description"}
                checked={status.automatic}
                disabled={busy || !status.configured}
                onCheckedChange={(automatic) =>
                  void action("updates_automatic", { automatic })
                }
              />
            </div>
            <p role="status" className="text-sm text-muted-foreground">
              {!status.configured ? (
                status.reason
              ) : status.phase === "checking" ? (
                t("Checking for updates…")
              ) : status.phase === "downloading" ? (
                t("Downloading version") + " " + (status.version ?? "") + "…"
              ) : status.phase === "ready" ? (
                t("Version") +
                " " +
                (status.version ?? "") +
                " " +
                t("is verified and ready to install.")
              ) : status.phase === "current" ? (
                <Localized text={"Relay is up to date."} />
              ) : (
                <Localized text={"No update check has completed yet."} />
              )}
            </p>
            <div className="flex flex-wrap gap-2">
              <Button
                variant="outline"
                size="sm"
                disabled={
                  busy ||
                  !status.configured ||
                  ["checking", "downloading", "ready"].includes(status.phase)
                }
                onClick={() => void action("updates_check")}
              >
                <Localized text={"Check for updates"} />
              </Button>
              {status.phase === "ready" && (
                <Button
                  size="sm"
                  disabled={busy}
                  onClick={() => void action("updates_install")}
                >
                  <Localized text={"Install and restart"} />
                </Button>
              )}
            </div>
            {status.phase === "ready" && (
              <p className="text-xs text-muted-foreground">
                <Localized
                  text={
                    "Stop desktop sessions, terminals and the pairing host before installing."
                  }
                />
              </p>
            )}
          </>
        )}
        {(failure || status?.failure) && (
          <p role="alert" className="text-sm text-destructive">
            {failure || status?.failure}
          </p>
        )}
      </CardContent>
    </Card>
  );
}
