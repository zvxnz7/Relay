import { useEffect, useState } from "react";
import { fetchMonitors } from "@/lib/tauri";
import type { Monitor } from "@tauri-apps/api/window";

/** Result state of the `useMonitors` hook. */
export type MonitorsState =
  | { status: "loading" }
  | { status: "ready"; data: Monitor[] }
  | { status: "error"; message: string };

/**
 * Loads the physical monitor layout from the Tauri window API once on mount.
 * Errors are surfaced explicitly — never swallowed.
 */
export function useMonitors(): MonitorsState {
  const [state, setState] = useState<MonitorsState>({ status: "loading" });

  useEffect(() => {
    let cancelled = false;

    fetchMonitors().then(
      (data) => {
        if (!cancelled) setState({ status: "ready", data });
      },
      (error: unknown) => {
        if (!cancelled) {
          setState({
            status: "error",
            message: error instanceof Error ? error.message : String(error),
          });
        }
      },
    );

    return () => {
      cancelled = true;
    };
  }, []);

  return state;
}
