import { useEffect, useState } from "react";
import { errorMessage, fetchAppInfo, type AppInfo } from "@/lib/tauri";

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
            message: errorMessage(error),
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
