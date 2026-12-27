import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";
import { useLocale } from "@/hooks/use-locale";
import {
  errorMessage,
  deviceCancel,
  deviceConfirm,
  deviceDisconnect,
  deviceForget,
  devicePair,
  deviceRetry,
  fetchDevices,
  onDeviceResync,
  onDeviceStatus,
  type DeviceView,
} from "@/lib/tauri";

/** Result state of the `useDevices` hook. */
export type DevicesState =
  | { status: "loading" }
  | { status: "ready"; data: DeviceView[] }
  | { status: "error"; message: string };

/**
 * Device actions, keyed by device id. Failures are surfaced as toasts —
 * never swallowed — and every action triggers a list refresh so the UI
 * converges on backend truth even if events were missed.
 */
export interface DeviceActions {
  pair: (deviceId: string) => Promise<void>;
  confirmPairing: (deviceId: string) => Promise<void>;
  cancelPairing: (deviceId: string) => Promise<void>;
  retry: (deviceId: string) => Promise<void>;
  disconnect: (deviceId: string) => Promise<void>;
  forget: (deviceId: string) => Promise<void>;
}

/** Result of the `useDevices` hook: state plus actions. */
export type UseDevicesResult = DevicesState & {
  actions: DeviceActions;
  /** Re-fetch the full device list from the backend. */
  refresh: () => void;
};

const ACTION_ERRORS: Record<keyof DeviceActions, string> = {
  pair: "Could not pair computer",
  confirmPairing: "Could not confirm pairing",
  cancelPairing: "Could not cancel pairing",
  retry: "Could not retry connection",
  disconnect: "Could not disconnect",
  forget: "Could not forget computer",
};

/**
 * Loads the discovered/paired device list and keeps it live: every
 * `device-status` or `device-resync` event from the backend triggers a full
 * re-fetch (simple and robust — the backend is the single source of truth).
 */
export function useDevices(): UseDevicesResult {
  const { t } = useLocale();
  const [state, setState] = useState<DevicesState>({ status: "loading" });
  // Generation counter: only the newest in-flight fetch may set state, so
  // rapid consecutive refreshes can never land out of order.
  const generation = useRef(0);

  const refresh = useCallback(() => {
    const gen = ++generation.current;
    fetchDevices().then(
      (data) => {
        if (gen === generation.current) setState({ status: "ready", data });
      },
      (error: unknown) => {
        if (gen === generation.current) {
          setState({
            status: "error",
            message: errorMessage(error),
          });
        }
      },
    );
  }, []);

  const invalidateRequests = useCallback(() => {
    generation.current++;
  }, []);

  useEffect(() => {
    let disposed = false;
    const cleanups: (() => void)[] = [];
    const subscribe = async () => {
      const results = await Promise.allSettled([
        onDeviceStatus(refresh),
        onDeviceResync(refresh),
      ]);
      for (const result of results) {
        if (result.status === "fulfilled") {
          if (disposed) result.value();
          else cleanups.push(result.value);
        } else if (!disposed) {
          toast.error(t("Device updates unavailable"), {
            description: errorMessage(result.reason),
          });
        }
      }
      if (!disposed) refresh();
    };
    void subscribe();

    return () => {
      disposed = true;
      invalidateRequests();
      for (const cleanup of cleanups) cleanup();
    };
  }, [refresh, invalidateRequests, t]);

  const run = useCallback(
    async (name: keyof DeviceActions, deviceId: string) => {
      try {
        const action: Record<
          keyof DeviceActions,
          (id: string) => Promise<void>
        > = {
          pair: devicePair,
          confirmPairing: deviceConfirm,
          cancelPairing: deviceCancel,
          retry: deviceRetry,
          disconnect: deviceDisconnect,
          forget: deviceForget,
        };
        await action[name](deviceId);
        refresh();
      } catch (error: unknown) {
        const message = errorMessage(error);
        toast.error(t(ACTION_ERRORS[name]), { description: message });
      }
    },
    [refresh, t],
  );

  const actions = useMemo<DeviceActions>(
    () => ({
      pair: (id) => run("pair", id),
      confirmPairing: (id) => run("confirmPairing", id),
      cancelPairing: (id) => run("cancelPairing", id),
      retry: (id) => run("retry", id),
      disconnect: (id) => run("disconnect", id),
      forget: (id) => run("forget", id),
    }),
    [run],
  );

  return { ...state, actions, refresh };
}
