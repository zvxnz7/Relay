import { useEffect, useState } from "react";
import { toast } from "sonner";
import { useLocale } from "@/hooks/use-locale";
import {
  errorMessage,
  quickConnect,
  sharedScreens,
  type DesktopScreen,
} from "@/lib/tauri";

/** Select among screens the host has explicitly shared with this controller. */
export function ScreenSwitcher({
  peer,
  address,
  sessionId,
  port,
  windowed,
}: {
  peer: string;
  address: string;
  sessionId: string;
  port: number;
  windowed?: boolean;
}) {
  const { t } = useLocale();
  const [screens, setScreens] = useState<DesktopScreen[] | null>(null);
  const [failure, setFailure] = useState("");
  const [switching, setSwitching] = useState(false);
  useEffect(() => {
    let active = true;
    void sharedScreens(peer, address).then(
      (value) => {
        if (active) setScreens(value);
      },
      (error: unknown) => {
        if (active) setFailure(errorMessage(error));
      },
    );
    return () => {
      active = false;
    };
  }, [peer, address]);

  async function switchScreen(next: number) {
    if (switching || next === port) return;
    setSwitching(true);
    try {
      await quickConnect(peer, address, next, sessionId);
    } catch (error) {
      toast.error(t("Could not switch screens"), {
        description: errorMessage(error),
      });
    } finally {
      setSwitching(false);
    }
  }
  if (failure)
    return (
      <p className="text-xs text-muted-foreground" role="status">
        {failure}
      </p>
    );
  if (!screens || screens.length < 2) return null;
  return (
    <div className="space-y-1 text-sm">
      <label className="block space-y-1">
        <span>{t("Remote screen")}</span>
        <select
          className="h-9 w-full rounded-md border bg-background px-3"
          value={port}
          disabled={switching}
          onChange={(event) => void switchScreen(Number(event.target.value))}
        >
          {screens.map((screen, index) => (
            <option key={screen.port} value={screen.port}>
              {t("Screen")} {index + 1} · {screen.label}
            </option>
          ))}
        </select>
      </label>
      {!windowed && (
        <p className="text-xs text-muted-foreground">
          {t(
            "On Windows, use Ctrl + Alt + Page Up / Page Down to switch screens while controlling.",
          )}
        </p>
      )}
    </div>
  );
}
