import { Localized } from "@/components/localized";
import { useEffect, useId, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Switch } from "@/components/ui/switch";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { errorMessage } from "@/lib/tauri";

interface BackgroundOptions {
  launchAtLogin: boolean;
  keepRunning: boolean;
  startInTray: boolean;
}

interface BackgroundStatus extends BackgroundOptions {
  trayAvailable: boolean;
  settingsError: string | null;
}

export function BackgroundPanel() {
  const id = useId();
  const [status, setStatus] = useState<BackgroundStatus>();
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let active = true;
    invoke<BackgroundStatus>("background_get").then(
      (value) => {
        if (active) setStatus(value);
      },
      (error: unknown) => {
        if (active) setFailure(errorMessage(error));
      },
    );
    return () => {
      active = false;
    };
  }, []);

  async function update(changes: Partial<BackgroundOptions>) {
    if (!status || busy) return;
    const options: BackgroundOptions = {
      launchAtLogin: status.launchAtLogin,
      keepRunning: status.keepRunning,
      startInTray: status.startInTray,
      ...changes,
    };
    if (!options.launchAtLogin || !options.keepRunning)
      options.startInTray = false;
    setBusy(true);
    setFailure("");
    try {
      setStatus(await invoke<BackgroundStatus>("background_set", { options }));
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
          <Localized text={"Startup and background"} />
        </CardTitle>
        <CardDescription>
          <Localized
            text={
              "Choose when Relay starts and whether hosting continues after closing the window."
            }
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-4">
        {!status && !failure && (
          <p role="status" className="text-sm text-muted-foreground">
            <Localized text={"Loading startup settings…"} />
          </p>
        )}
        {status && (
          <>
            <div className="flex items-center justify-between gap-4">
              <div>
                <p id={id + "-launch-label"} className="text-sm font-medium">
                  <Localized text={"Launch at login"} />
                </p>
                <p
                  id={id + "-launch-description"}
                  className="text-xs text-muted-foreground"
                >
                  <Localized
                    text={"Register Relay for this user’s desktop session."}
                  />
                </p>
              </div>
              <Switch
                aria-labelledby={id + "-launch-label"}
                aria-describedby={id + "-launch-description"}
                checked={status.launchAtLogin}
                disabled={busy}
                onCheckedChange={(launchAtLogin) =>
                  void update({ launchAtLogin })
                }
              />
            </div>
            <div className="flex items-center justify-between gap-4">
              <div>
                <p id={id + "-tray-label"} className="text-sm font-medium">
                  <Localized text={"Keep running in the tray"} />
                </p>
                <p
                  id={id + "-tray-description"}
                  className="text-xs text-muted-foreground"
                >
                  <Localized
                    text={
                      "Closing the window keeps the host available. Quit from the tray to stop hosting."
                    }
                  />
                </p>
              </div>
              <Switch
                aria-labelledby={id + "-tray-label"}
                aria-describedby={id + "-tray-description"}
                checked={status.keepRunning}
                disabled={busy || !status.trayAvailable}
                onCheckedChange={(keepRunning) => void update({ keepRunning })}
              />
            </div>
            <div className="flex items-center justify-between gap-4">
              <div>
                <p id={id + "-start-label"} className="text-sm font-medium">
                  <Localized text={"Start in the tray"} />
                </p>
                <p
                  id={id + "-start-description"}
                  className="text-xs text-muted-foreground"
                >
                  <Localized
                    text={"Hide the window when Relay launches at login."}
                  />
                </p>
              </div>
              <Switch
                aria-labelledby={id + "-start-label"}
                aria-describedby={id + "-start-description"}
                checked={status.startInTray}
                disabled={
                  busy ||
                  !status.trayAvailable ||
                  !status.launchAtLogin ||
                  !status.keepRunning
                }
                onCheckedChange={(startInTray) => void update({ startInTray })}
              />
            </div>
            {!status.trayAvailable && (
              <p className="text-xs text-muted-foreground">
                <Localized
                  text={"The system tray is unavailable on this desktop."}
                />
              </p>
            )}
            {status.settingsError && (
              <p role="alert" className="text-sm text-destructive">
                {status.settingsError}
              </p>
            )}
          </>
        )}
        {failure && (
          <p role="alert" className="text-sm text-destructive">
            {failure}
          </p>
        )}
      </CardContent>
    </Card>
  );
}
