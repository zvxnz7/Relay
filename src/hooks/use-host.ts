import { HostContext } from "@/lib/host-context";
import { useContext, useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { useLocale } from "@/hooks/use-locale";
import { errorMessage, fetchHostStatus, type HostStatus } from "@/lib/tauri";

type HostState =
  | { status: "loading" }
  | { status: "ready"; data: HostStatus }
  | { status: "error"; message: string };

/** Share a single queue and refresh timer across routes. */
export function useHostManager() {
  const { t } = useLocale();
  const [state, setState] = useState<HostState>({ status: "loading" });
  const generation = useRef(0);
  const refresh = useCallback(async () => {
    const current = ++generation.current;
    try {
      const data = await fetchHostStatus();
      if (current === generation.current)
        // Reuse unchanged IPC snapshots so idle polls don't redraw every route.
        setState((previous) =>
          previous.status === "ready" &&
          JSON.stringify(previous.data) === JSON.stringify(data)
            ? previous
            : { status: "ready", data },
        );
    } catch (error) {
      if (current === generation.current)
        setState({ status: "error", message: errorMessage(error) });
    }
  }, []);

  const invalidate = useCallback(() => {
    generation.current++;
  }, []);

  useEffect(() => {
    const initial = setTimeout(() => void refresh(), 0);
    const timer = setInterval(() => void refresh(), 2500);
    return () => {
      clearTimeout(initial);
      clearInterval(timer);
      invalidate();
    };
  }, [refresh, invalidate]);

  const run = useCallback(
    async (action: () => Promise<unknown>) => {
      try {
        await action();
        await refresh();
        return true;
      } catch (error) {
        toast.error(t("Host action failed"), {
          description: errorMessage(error),
        });
        return false;
      }
    },
    [refresh, t],
  );

  return { ...state, refresh, run };
}

export function useHost() {
  const host = useContext(HostContext);
  if (!host) throw new Error("Missing host context");
  return host;
}
