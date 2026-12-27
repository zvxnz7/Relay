import { useId, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { ConfirmAction } from "@/components/confirm-action";
import { useLocale } from "@/hooks/use-locale";
import { errorMessage } from "@/lib/tauri";

interface WakeProfile {
  mac: string;
  endpoint: string;
}

const prefix = "relay.wake.";

function profile(id: string): WakeProfile | undefined {
  try {
    const raw = localStorage.getItem(prefix + id);
    if (!raw) return undefined;
    const value: unknown = JSON.parse(raw);
    if (
      typeof value === "object" &&
      value !== null &&
      "mac" in value &&
      "endpoint" in value &&
      typeof value.mac === "string" &&
      typeof value.endpoint === "string"
    ) {
      return { mac: value.mac, endpoint: value.endpoint };
    }
  } catch {
    return undefined;
  }
  return undefined;
}

/** Local wake settings are entered explicitly for each paired device. */
export function DeviceActions({
  id,
  name,
  endpoint,
}: {
  id: string;
  name: string;
  endpoint: string | null;
}) {
  const { t } = useLocale();
  const wakeFormId = useId();
  const wakeButtonRef = useRef<HTMLButtonElement>(null);
  const [wake, setWake] = useState(() => profile(id));
  const [editing, setEditing] = useState(false);
  const [mac, setMac] = useState("");
  const [destination, setDestination] = useState("");
  const [message, setMessage] = useState("");
  const [failure, setFailure] = useState("");

  async function sleep() {
    setMessage("");
    setFailure("");
    try {
      if (!endpoint) throw new Error(t("The host has no pairing address"));
      const response = await invoke<
        "completed" | { error: { message: string } }
      >("management_request", {
        peer: id,
        endpoint,
        request: { power: { action: "sleep" } },
      });
      if (typeof response === "object") throw new Error(response.error.message);
      setMessage(t("Sleep requested"));
    } catch (error) {
      setFailure(errorMessage(error));
    }
  }

  return (
    <div className="space-y-2 border-t pt-3">
      <div className="flex flex-wrap gap-2">
        <ConfirmAction
          trigger="Sleep host"
          title="Put this host to sleep?"
          description="The host may stop responding until it wakes."
          confirm="Confirm sleep"
          subject={name}
          disabled={!endpoint}
          onConfirm={() => void sleep()}
        />
        {wake && (
          <Button
            size="sm"
            variant="outline"
            onClick={() =>
              void (async () => {
                setMessage("");
                setFailure("");
                try {
                  await invoke("wake_device", {
                    mac: wake.mac,
                    endpoint: wake.endpoint,
                  });
                  setMessage(t("Wake packet sent"));
                } catch (error) {
                  setFailure(errorMessage(error));
                }
              })()
            }
          >
            {t("Wake host")}
          </Button>
        )}
        <Button
          size="sm"
          variant="outline"
          ref={wakeButtonRef}
          aria-expanded={editing}
          aria-controls={editing ? wakeFormId : undefined}
          onClick={() => {
            setEditing(!editing);
            setMac(wake?.mac ?? "");
            setDestination(wake?.endpoint ?? "");
            setFailure("");
            setMessage("");
          }}
        >
          {t("Wake settings")}
        </Button>
      </div>
      {editing && (
        <form
          id={wakeFormId}
          className="space-y-2"
          onSubmit={(event) => {
            event.preventDefault();
            setFailure("");
            setMessage("");
            try {
              if (
                !/^(?:[\da-f]{2}[:-]){5}[\da-f]{2}$/i.test(mac.trim()) ||
                !destination.trim()
              )
                throw new Error(t("Enter a MAC address and wake destination"));
              const next = { mac: mac.trim(), endpoint: destination.trim() };
              localStorage.setItem(prefix + id, JSON.stringify(next));
              setWake(next);
              setEditing(false);
              wakeButtonRef.current?.focus();
              setMessage(t("Wake settings saved"));
            } catch (error) {
              setFailure(errorMessage(error));
            }
          }}
        >
          <label className="block space-y-1 text-sm">
            <span>{t("Device MAC address")}</span>
            <Input
              placeholder="00:11:22:33:44:55"
              value={mac}
              onChange={(event) => setMac(event.target.value)}
            />
          </label>
          <label className="block space-y-1 text-sm">
            <span>{t("Device wake destination")}</span>
            <Input
              placeholder="192.168.1.255:9"
              value={destination}
              onChange={(event) => setDestination(event.target.value)}
            />
          </label>
          <Button size="sm" type="submit">
            {t("Save wake settings")}
          </Button>
        </form>
      )}
      <p role="status" className="text-xs text-muted-foreground">
        {message}
      </p>
      {failure && (
        <p role="alert" className="text-xs text-destructive">
          {failure}
        </p>
      )}
    </div>
  );
}
