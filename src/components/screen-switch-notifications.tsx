import { useEffect } from "react";
import { listen } from "@tauri-apps/api/event";
import { toast } from "sonner";
import { useLocale } from "@/hooks/use-locale";

/** Surface failures from native screen shortcuts even when the viewer is open. */
export function ScreenSwitchNotifications() {
  const { t } = useLocale();
  useEffect(() => {
    if (!("__TAURI_INTERNALS__" in window)) return;
    let active = true;
    const subscription = listen<string>("screen-switch-error", (event) => {
      if (active)
        toast.error(t("Could not switch screens"), {
          description: event.payload,
        });
    });
    void subscription.catch((error: unknown) =>
      console.warn("Screen switch notifications unavailable", error),
    );
    return () => {
      active = false;
      void subscription.then(
        (unlisten) => unlisten(),
        () => {},
      );
    };
  }, [t]);
  return null;
}
