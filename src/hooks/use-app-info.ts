import { useEffect, useState } from "react";
import { fetchAppInfo, type AppInfo } from "@/lib/tauri";

/** Result state of the `useAppInfo` hook. */
export type AppInfoState =
  | { status: "loading" }
  | { status: "ready"; data: AppInfo }
  | { status: "error"; message: string };

/**
 * Loads application/host information from the Rust backend once on mount.
 * Errors are surfaced explicitly — never swallowed.
 */
export function useAppInfo(): AppInfoState {
  const [state, setState] = useState<AppInfoState>({ status: "loading" });

  useEffect(() => {
    let cancelled = false;

    fetchAppInfo().then(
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
