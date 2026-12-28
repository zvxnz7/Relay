import { useRef, useState, useEffect } from "react";
import { toast } from "sonner";
import { useLocale } from "@/hooks/use-locale";
import {
  deviceConfirm,
  fetchDevices,
  sharedScreens,
  errorMessage,
} from "@/lib/tauri";
export function usePairAndConnect(
  connect: (peer: string, address: string) => Promise<void>,
) {
  const { t } = useLocale();
  const [waiting, setWaiting] = useState("");
  const pending = useRef<AbortController | null>(null);
  useEffect(() => () => pending.current?.abort(), []);

  async function pairAndConnect(peer: string, code: string) {
    if (pending.current) return;
    const job = new AbortController();
    pending.current = job;
    setWaiting(peer);
    try {
      await deviceConfirm(peer);
      const timeout = AbortSignal.timeout(120000);
      let attempts = 0;
      while (!job.signal.aborted && !timeout.aborted) {
        const device = (await fetchDevices()).find((d) => d.deviceId === peer);
        if (job.signal.aborted) return;
        if (
          !device ||
          device.state === "failed" ||
          (device.pairingCode && device.pairingCode !== code)
        )
          throw new Error(t("Pairing ended. Check the code and try again."));
        if (device.trusted && device.endpoint && !device.internet) {
          // The host may still be registering displays after mutual confirmation.
          const screens = await sharedScreens(peer, device.endpoint);
          if (job.signal.aborted) return;
          if (timeout.aborted) break;
          if (screens.length) {
            await connect(peer, device.endpoint);
            return;
          }
          if (++attempts >= 6)
            throw new Error(
              t(
                "Paired. Enable unattended access on the host, then click Connect.",
              ),
            );
        }
        await new Promise((resolve) => setTimeout(resolve, 500));
      }
      if (!job.signal.aborted) throw new Error(t("Confirmation timed out."));
    } catch (error) {
      if (!job.signal.aborted) toast.error(errorMessage(error));
    } finally {
      if (pending.current === job) {
        pending.current = null;
        setWaiting("");
      }
    }
  }

  return {
    waiting,
    stopWaiting: () => pending.current?.abort(),
    pairAndConnect,
  };
}
