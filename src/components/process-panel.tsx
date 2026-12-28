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

type Process = {
  pid: number;
  name: string;
  cpuPercent: number;
  memory: number;
  started: string | null;
};
type Response =
  | "completed"
  | { processes: { processes: Process[]; truncated: boolean } }
  | { error: { message: string } };

export function ProcessPanel({
  peer,
  endpoint,
}: {
  peer: string;
  endpoint: string;
}) {
  const { t } = useLocale();
  const [processes, setProcesses] = useState<Process[]>();
  const [truncated, setTruncated] = useState(false);
  const [search, setSearch] = useState("");
  const [sort, setSort] = useState<"cpu" | "memory" | "name" | "pid">("cpu");
  const [pending, setPending] = useState<Process>();
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");

  async function request(request: unknown): Promise<Response> {
    const response = await invoke<Response>("management_request", {
      peer,
      endpoint,
      request,
    });
    if (typeof response === "object" && "error" in response)
      throw new Error(response.error.message);
    return response;
  }
  async function refresh() {
    setBusy(true);
    setMessage("");
    try {
      const response = await request("processes");
      if (typeof response !== "object" || !("processes" in response))
        throw new Error("Unexpected process response");
      setProcesses(response.processes.processes);
      setTruncated(response.processes.truncated);
    } catch (e) {
      setMessage(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  async function terminate() {
    if (!pending?.started) return;
    setBusy(true);
    setMessage("");
    try {
      await request({
        terminateProcess: { pid: pending.pid, started: pending.started },
      });
      setPending(undefined);
      await refresh();
    } catch (e) {
      setMessage(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  const visible = (processes ?? [])
    .filter(
      (p) =>
        p.name.toLowerCase().includes(search.toLowerCase()) ||
        String(p.pid).includes(search),
    )
    .sort((a, b) =>
      sort === "cpu"
        ? b.cpuPercent - a.cpuPercent
        : sort === "memory"
          ? b.memory - a.memory
          : sort === "name"
            ? a.name.localeCompare(b.name)
            : a.pid - b.pid,
    );
  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <Localized text={"Remote processes"} />
        </CardTitle>
        <CardDescription>
          <Localized
            text={
              "Listing and termination require separate permissions on the host."
            }
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        <div className="flex flex-wrap gap-2">
          <Button
            disabled={busy || !endpoint.trim()}
            onClick={() => void refresh()}
          >
            <Localized text={"Refresh processes"} />
          </Button>
          <Input
            className="max-w-56"
            aria-label={t("Filter processes")}
            placeholder={t("Name or PID")}
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
          <select
            aria-label={t("Sort processes")}
            className="rounded-md border bg-background p-2 text-sm"
            value={sort}
            onChange={(e) => setSort(e.target.value as typeof sort)}
          >
            <option value="cpu">{t("CPU usage")}</option>
            <option value="memory">{t("Memory usage")}</option>
            <option value="name">{t("Name")}</option>
            <option value="pid">PID</option>
          </select>
        </div>
        {pending && (
          <div className="flex flex-wrap items-center gap-2 rounded-md border p-3 text-sm">
            <Localized text={"Terminate"} /> {pending.name} (PID {pending.pid})?
            <Button
              variant="destructive"
              disabled={busy}
              onClick={() => void terminate()}
            >
              <Localized text={"Confirm termination"} />
            </Button>
            <Button variant="outline" onClick={() => setPending(undefined)}>
              <Localized text={"Cancel"} />
            </Button>
          </div>
        )}
        {processes && (
          <div className="max-h-96 overflow-auto rounded-md border">
            <table className="w-full text-left text-sm">
              <thead className="sticky top-0 bg-muted">
                <tr>
                  <th className="p-2">
                    <Localized text={"Process"} />
                  </th>
                  <th className="p-2">CPU</th>
                  <th className="p-2">
                    <Localized text={"Memory"} />
                  </th>
                  <th className="p-2">
                    <Localized text={"Action"} />
                  </th>
                </tr>
              </thead>
              <tbody>
                {visible.map((p) => (
                  <tr key={p.pid} className="border-t">
                    <td className="p-2">
                      {p.name}{" "}
                      <span className="text-muted-foreground">· {p.pid}</span>
                    </td>
                    <td className="p-2">{p.cpuPercent.toFixed(1)}%</td>
                    <td className="p-2">
                      {(p.memory / 1024 ** 2).toFixed(1)} MiB
                    </td>
                    <td className="p-2">
                      <Button
                        variant="outline"
                        disabled={!p.started || busy}
                        onClick={() => setPending(p)}
                      >
                        <Localized text={"Terminate"} />
                      </Button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        {truncated && (
          <p className="text-xs text-muted-foreground">
            <Localized text={"The host returned its first 1,024 processes."} />
          </p>
        )}
        {message && (
          <p role="status" className="text-sm text-destructive">
            {t(message)}
          </p>
        )}
      </CardContent>
    </Card>
  );
}
