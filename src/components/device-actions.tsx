import { Localized } from "@/components/localized";
import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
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
  endpoint,
}: {
  id: string;
  endpoint: string | null;
}) {
  const [wake, setWake] = useState(() => profile(id));
  const [editing, setEditing] = useState(false);
  const [mac, setMac] = useState("");
  const [destination, setDestination] = useState("");
  const [confirmSleep, setConfirmSleep] = useState(false);
  const [message, setMessage] = useState("");
  async function sleep() {
    setConfirmSleep(false);
    setMessage("");
    try {
      if (!endpoint) throw new Error("The host has no pairing address");
      const response = await invoke<
        "completed" | { error: { message: string } }
      >("management_request", {
        peer: id,
        endpoint,
        request: { power: { action: "sleep" } },
      });
      if (typeof response === "object") throw new Error(response.error.message);
      setMessage("Sleep requested");
    } catch (e) {
      setMessage(errorMessage(e));
    }
  }
  return (
    <div className="space-y-2 border-t pt-3">
      <div className="flex flex-wrap gap-2">
        {confirmSleep ? (
          <>
            <Button
              size="sm"
              variant="destructive"
              onClick={() => void sleep()}
            >
              <Localized text={"Confirm sleep"} />
            </Button>
            <Button
              size="sm"
              variant="outline"
              onClick={() => setConfirmSleep(false)}
            >
              <Localized text={"Cancel"} />
            </Button>
          </>
        ) : (
          <Button
            size="sm"
            variant="outline"
            disabled={!endpoint}
            onClick={() => setConfirmSleep(true)}
          >
            <Localized text={"Sleep host"} />
          </Button>
        )}
        {wake && (
          <Button
            size="sm"
            variant="outline"
            onClick={() =>
              void (async () => {
                try {
                  await invoke("wake_device", {
                    mac: wake.mac,
                    endpoint: wake.endpoint,
                  });
                  setMessage("Wake packet sent");
                } catch (e) {
                  setMessage(errorMessage(e));
                }
              })()
            }
          >
            <Localized text={"Wake host"} />
          </Button>
        )}
        <Button
          size="sm"
          variant="outline"
          onClick={() => {
            setEditing(!editing);
            setMac(wake?.mac ?? "");
            setDestination(wake?.endpoint ?? "");
          }}
        >
          <Localized text={"Wake settings"} />
        </Button>
      </div>
      {editing && (
        <form
          className="space-y-2"
          onSubmit={(e) => {
            e.preventDefault();
            try {
              if (
                !/^(?:[\da-f]{2}[:-]){5}[\da-f]{2}$/i.test(mac.trim()) ||
                !destination.trim()
              )
                throw new Error("Enter a MAC address and wake destination");
              const next = { mac: mac.trim(), endpoint: destination.trim() };
              localStorage.setItem(prefix + id, JSON.stringify(next));
              setWake(next);
              setEditing(false);
              setMessage("Wake settings saved");
            } catch (e) {
              setMessage(errorMessage(e));
            }
          }}
        >
          <Input
            aria-label="Device MAC address"
            placeholder="00:11:22:33:44:55"
            value={mac}
            onChange={(e) => setMac(e.target.value)}
          />
          <Input
            aria-label="Device wake destination"
            placeholder="192.168.1.255:9"
            value={destination}
            onChange={(e) => setDestination(e.target.value)}
          />
          <Button size="sm" type="submit">
            <Localized text={"Save wake settings"} />
          </Button>
        </form>
      )}
      <p role="status" className="text-xs text-muted-foreground">
        {message}
      </p>
    </div>
  );
}
