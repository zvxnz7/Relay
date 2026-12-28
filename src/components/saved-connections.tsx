import { Localized } from "@/components/localized";
import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { useNavigate } from "react-router-dom";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { errorMessage } from "@/lib/tauri";
import { useLocale } from "@/hooks/use-locale";

interface SavedConnection {
  peer: string;
  name: string | null;
  display: string;
  displayLabel?: string | null;
  host: boolean;
  address: string;
}

interface ConnectionList {
  connections: SavedConnection[];
  errors: string[];
}

export function SavedConnections() {
  const { t } = useLocale();
  const [list, setList] = useState<ConnectionList>();
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);
  const navigate = useNavigate();
  const refresh = useCallback(async () => {
    try {
      setList(await invoke<ConnectionList>("connections_list"));
      setFailure("");
    } catch (error) {
      setFailure(errorMessage(error));
    }
  }, []);

  useEffect(() => {
    let active = true;
    void invoke<ConnectionList>("connections_list").then(
      (value) => {
        if (active) setList(value);
      },
      (error: unknown) => {
        if (active) setFailure(errorMessage(error));
      },
    );
    return () => {
      active = false;
    };
  }, []);

  async function act(connection: SavedConnection, forget: boolean) {
    setBusy(true);
    try {
      await invoke(forget ? "connection_forget" : "connection_reconnect", {
        peer: connection.peer,
        display: connection.display,
        ...(forget ? { host: connection.host } : {}),
      });
      if (forget) {
        await refresh();
        toast.success(t("Saved access removed"));
      } else {
        navigate(`/remote-desktop?device=${connection.peer}`);
      }
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }

  if (!failure && !list?.connections.length && !list?.errors.length)
    return null;
  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <Localized text={"Saved connections"} />
        </CardTitle>
        <CardDescription>
          <Localized
            text={
              "Reconnect with the permissions you selected earlier. Remembered sharing starts when Relay runs on this computer."
            }
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        {[failure, ...(list?.errors ?? [])].filter(Boolean).map((message) => (
          <p key={message} role="alert" className="text-sm text-destructive">
            {message}
          </p>
        ))}
        {list?.connections.map((connection) => (
          <div
            key={`${connection.host}-${connection.peer}-${connection.display}`}
            className="flex flex-wrap items-center justify-between gap-3 rounded-lg border p-3"
          >
            <div className="min-w-0">
              <p className="text-sm font-medium">
                {connection.name ?? `${connection.peer.slice(0, 12)}…`}
                {" · "}
                {connection.host ? (
                  <Localized text={"Remembered sharing"} />
                ) : (
                  <Localized text={"Previous connection"} />
                )}
              </p>
              <p className="break-all text-xs text-muted-foreground">
                {connection.address} ·{" "}
                {connection.displayLabel ?? (
                  <Localized text="Display unavailable" />
                )}
              </p>
            </div>
            <div className="flex gap-2">
              {!connection.host && (
                <Button
                  size="sm"
                  disabled={busy}
                  onClick={() => void act(connection, false)}
                >
                  <Localized text={"Reconnect"} />
                </Button>
              )}
              <Button
                variant="outline"
                size="sm"
                disabled={busy}
                onClick={() => void act(connection, true)}
              >
                {connection.host ? (
                  <Localized text={"Revoke access"} />
                ) : (
                  <Localized text={"Forget"} />
                )}
              </Button>
            </div>
          </div>
        ))}
      </CardContent>
    </Card>
  );
}
