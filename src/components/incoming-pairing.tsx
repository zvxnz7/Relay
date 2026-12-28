import { useState } from "react";
import { toast } from "sonner";
import { useHost } from "@/hooks/use-host";
import { useLocale } from "@/hooks/use-locale";
import { respondToPairing } from "@/lib/tauri";
import { Button } from "@/components/ui/button";
import { Localized } from "@/components/localized";

export function IncomingPairing() {
  const host = useHost();
  const { t } = useLocale();
  const [approving, setApproving] = useState("");
  if (host.status !== "ready" || (!approving && !host.data.pending.length))
    return null;
  return (
    <aside
      aria-live="polite"
      className="max-h-[50dvh] shrink-0 space-y-2 overflow-auto border-b border-primary/30 bg-card px-6 py-3 text-sm"
    >
      {approving && (
        <p role="status">{t("Waiting for confirmation on the controller…")}</p>
      )}
      {host.data.pending
        .filter((request) => request.requestId !== approving)
        .map((request) => (
          <div key={request.requestId} className="mx-auto max-w-3xl space-y-2">
            <p className="font-medium">
              {t("Pairing request from")} {request.controllerName}
            </p>
            <details className="text-xs text-muted-foreground">
              <summary className="cursor-pointer">
                {t("Full security fingerprint")}
              </summary>
              <p className="break-all font-mono">{request.controllerId}</p>
            </details>
            <p>
              <Localized text={"Compare this code on the controller."} />
            </p>
            <p className="font-mono text-xl font-semibold">{request.code}</p>
            <p className="text-xs text-muted-foreground">
              {t(
                "Pair and allow access lets this controller view and control all current screens, sync clipboard and transfer files whenever Relay runs until you disable access.",
              )}
            </p>
            {host.data.trusted.some((device) => device.unattended) && (
              <p className="text-xs">
                {t(
                  "Another controller already has access. Disable its access in Devices to switch controllers.",
                )}
              </p>
            )}
            <div className="flex flex-wrap gap-2">
              <Button
                size="sm"
                disabled={
                  !!approving ||
                  host.data.trusted.some((device) => device.unattended)
                }
                onClick={async () => {
                  setApproving(request.requestId);
                  const enabled = await host.run(() =>
                    respondToPairing(request.requestId, true, true),
                  );
                  setApproving("");
                  if (enabled) toast.success(t("Unattended access enabled"));
                }}
              >
                {t("Codes match · Pair and allow access")}
              </Button>
              <Button
                variant="outline"
                size="sm"
                onClick={() =>
                  void host.run(() => respondToPairing(request.requestId, true))
                }
              >
                <Localized text={"Codes match · Pair only"} />
              </Button>
              <Button
                size="sm"
                variant="outline"
                onClick={() =>
                  void host.run(() =>
                    respondToPairing(request.requestId, false),
                  )
                }
              >
                <Localized text={"Deny"} />
              </Button>
            </div>
          </div>
        ))}
    </aside>
  );
}
