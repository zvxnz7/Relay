import { Localized } from "@/components/localized";
import { useLocale } from "@/hooks/use-locale";
import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { errorMessage } from "@/lib/tauri";

type Action = "shutdown" | "restart" | "sleep" | "hibernate" | "lock";
type Capability = { action: Action; available: boolean | null; detail: string };
type Operation = {
  id: number;
  action: Action;
  executeAt: number;
  status: string;
  detail: string | null;
};
type Response =
  | "completed"
  | { powerCapabilities: { capabilities: Capability[] } }
  | { scheduledPower: { operations: Operation[] } }
  | { powerScheduled: { operation: Operation } }
  | { error: { message: string } };
const actions: Action[] = ["shutdown", "restart", "sleep", "hibernate", "lock"];
const actionLabels: Record<Action, string> = {
  shutdown: "Shutdown",
  restart: "Restart",
  sleep: "Sleep",
  hibernate: "Hibernate",
  lock: "Lock",
};

export function PowerPanel({
  peer,
  endpoint,
}: {
  peer: string;
  endpoint: string;
}) {
  const { t } = useLocale();
  const [capabilities, setCapabilities] = useState<Capability[]>();
  const [operations, setOperations] = useState<Operation[]>([]);
  const [pending, setPending] = useState<Action>();
  const [scheduled, setScheduled] = useState(false);
  const [delay, setDelay] = useState("60");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");

  async function request(request: unknown): Promise<Response> {
    const result = await invoke<Response>("management_request", {
      peer,
      endpoint,
      request,
    });
    if (typeof result === "object" && "error" in result)
      throw new Error(result.error.message);
    return result;
  }
  async function load() {
    setBusy(true);
    setMessage("");
    try {
      const support = await request("powerCapabilities");
      if (typeof support !== "object" || !("powerCapabilities" in support))
        throw new Error("Unexpected power capabilities");
      setCapabilities(support.powerCapabilities.capabilities);
      const result = await request("scheduledPower");
      if (typeof result !== "object" || !("scheduledPower" in result))
        throw new Error("Unexpected power schedule");
      setOperations(result.scheduledPower.operations);
    } catch (e) {
      setMessage(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  async function confirm() {
    if (!pending) return;
    const seconds = Number(delay);
    if (
      scheduled &&
      (!Number.isInteger(seconds) || seconds < 10 || seconds > 86400)
    ) {
      setMessage("Enter a delay from 10 to 86,400 seconds.");
      return;
    }
    setBusy(true);
    setMessage("");
    try {
      const result = await request(
        scheduled
          ? { schedulePower: { action: pending, delaySeconds: seconds } }
          : { power: { action: pending } },
      );
      if (typeof result === "object" && "powerScheduled" in result) {
        setOperations((old) => [...old, result.powerScheduled.operation]);
        setMessage("Power operation scheduled");
      } else setMessage("Power operation requested");
      setPending(undefined);
    } catch (e) {
      setMessage(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  async function cancel(id: number) {
    setBusy(true);
    setMessage("");
    try {
      await request({ cancelPower: { id } });
      setOperations((old) =>
        old.map((o) => (o.id === id ? { ...o, status: "cancelled" } : o)),
      );
    } catch (e) {
      setMessage(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <Localized text={"Remote power"} />
        </CardTitle>
        <CardDescription>
          <Localized
            text={
              "Power actions require a host-local grant and operating system permission."
            }
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        <Button
          variant="outline"
          disabled={busy || !endpoint}
          onClick={() => void load()}
        >
          <Localized text={"Check power support"} />
        </Button>
        {capabilities && (
          <>
            <label className="flex items-center gap-2 text-sm">
              {t("Timing")}
              <select
                className="rounded-md border bg-background p-2"
                value={scheduled ? "scheduled" : "immediate"}
                onChange={(e) => setScheduled(e.target.value === "scheduled")}
              >
                <option value="immediate">{t("Immediately")}</option>
                <option value="scheduled">{t("After a delay")}</option>
              </select>
            </label>
            {scheduled && (
              <Input
                aria-label={t("Delay in seconds")}
                type="number"
                min={10}
                max={86400}
                value={delay}
                onChange={(e) => setDelay(e.target.value)}
              />
            )}
            <div className="flex flex-wrap gap-2">
              {actions.map((action) => {
                const support = capabilities.find((c) => c.action === action);
                return (
                  <Button
                    key={action}
                    variant="outline"
                    title={support?.detail}
                    disabled={busy || support?.available === false}
                    onClick={() => setPending(action)}
                  >
                    {t(actionLabels[action])}
                  </Button>
                );
              })}
            </div>
            <div className="space-y-1 text-xs text-muted-foreground">
              {capabilities.map((c) => (
                <p key={c.action}>
                  {t(c.action)} ·{" "}
                  {c.available === null ? (
                    t("Checked on use")
                  ) : c.available ? (
                    t("Supported")
                  ) : (
                    <Localized text={"Unavailable"} />
                  )}{" "}
                  · {c.detail}
                </p>
              ))}
            </div>
          </>
        )}
        {pending && (
          <div className="flex flex-wrap items-center gap-2 rounded-md border p-3 text-sm">
            <Localized text={"Confirm"} /> {t(actionLabels[pending])}
            {scheduled ? ` ${t("in")} ${delay} ${t("seconds")}` : ""}{" "}
            {t("on this host?")}
            <Button
              variant="destructive"
              disabled={busy}
              onClick={() => void confirm()}
            >
              <Localized text={"Confirm"} />
            </Button>
            <Button variant="outline" onClick={() => setPending(undefined)}>
              <Localized text={"Cancel"} />
            </Button>
          </div>
        )}
        {operations.map((operation) => (
          <div
            key={operation.id}
            className="flex flex-wrap items-center gap-2 text-sm"
          >
            {operation.action} ·{" "}
            {new Date(operation.executeAt * 1000).toLocaleString()} ·{" "}
            {operation.status}
            {operation.detail && <span>{operation.detail}</span>}
            {operation.status === "pending" && (
              <Button
                variant="outline"
                disabled={busy}
                onClick={() => void cancel(operation.id)}
              >
                <Localized text={"Cancel"} />
              </Button>
            )}
          </div>
        ))}
        {message && (
          <p role="status" className="text-sm text-muted-foreground">
            {t(message)}
          </p>
        )}
      </CardContent>
    </Card>
  );
}
