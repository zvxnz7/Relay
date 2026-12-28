import { Localized } from "@/components/localized";
import { useLocale } from "@/hooks/use-locale";
import { lazy, Suspense, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import { errorMessage } from "@/lib/tauri";
import {
  listing,
  type AdminAction,
  type AdminMode,
  type AdminRequest,
  type AdminResult,
} from "@/lib/administration";

const TerminalWorkspace = lazy(() =>
  import("@/components/terminal-workspace").then((m) => ({
    default: m.TerminalWorkspace,
  })),
);

type Reply =
  | { administration: { response: AdminResult } }
  | { error: { message: string } };
const modes: [AdminMode, string][] = [
  ["containers", "Docker containers"],
  ["composeProjects", "Compose projects"],
  ["dockerAssets", "Images and volumes"],
  ["systemd", "Linux services"],
  ["windows", "Windows services"],
  ["scheduledTasks", "Scheduled tasks and timers"],
  ["shortcuts", "Host command shortcuts"],
];
const basic: AdminAction[] = ["start", "stop", "restart"];
const title = (s: string) => s[0]!.toUpperCase() + s.slice(1);

export function ServerAdministration({
  peer,
  endpoint,
  os,
}: {
  peer: string;
  endpoint: string;
  os?: string;
}) {
  return (
    <AdministrationSession
      key={peer + "|" + endpoint}
      peer={peer}
      endpoint={endpoint}
      os={os}
    />
  );
}

function AdministrationSession({
  peer,
  endpoint,
  os,
}: {
  peer: string;
  endpoint: string;
  os?: string;
}) {
  const { t } = useLocale();
  const [mode, setMode] = useState<AdminMode>("containers");
  const [result, setResult] = useState<AdminResult>();
  const [log, setLog] = useState("");
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const [pending, setPending] = useState<{
    label: string;
    request: AdminRequest;
  }>();
  const [container, setContainer] = useState<{ id: string; name: string }>();

  async function send(request: AdminRequest) {
    const reply = await invoke<Reply>("management_request", {
      peer,
      endpoint,
      request: { administration: { request } },
    });
    if ("error" in reply) throw new Error(reply.error.message);
    if (!("administration" in reply))
      throw new Error("Unexpected administration response");
    return reply.administration.response;
  }
  async function load() {
    setBusy(true);
    setMessage("");
    setLog("");
    setPending(undefined);
    try {
      setResult(await send(listing(mode)));
    } catch (error) {
      setResult(undefined);
      setMessage(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }
  async function showLog(engine: "docker" | "systemd", name: string) {
    setBusy(true);
    setMessage("");
    setLog("");
    try {
      const response = await send({ logs: { engine, name } });
      if (typeof response === "object" && "text" in response)
        setLog(response.text.output || "No log entries.");
      else throw new Error("Unexpected log response");
    } catch (error) {
      setMessage(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }
  async function confirm() {
    if (!pending) return;
    setBusy(true);
    setMessage("");
    try {
      const response = await send(pending.request);
      setPending(undefined);
      if (typeof response === "object" && "text" in response)
        setLog(response.text.output || "Command completed without output.");
      setResult(await send(listing(mode)));
      setMessage("Operation completed.");
    } catch (error) {
      setMessage(errorMessage(error));
    } finally {
      setBusy(false);
    }
  }
  function control(
    engine: "docker" | "systemd" | "windows",
    name: string,
    label: string,
    action: AdminAction,
  ) {
    setPending({
      label: `${t(title(action))} ${label}`,
      request: { control: { engine, name, action, confirmed: true } },
    });
  }

  return (
    <div className="space-y-4 border-t pt-4">
      <div>
        <h3 className="text-sm font-medium">
          <Localized text={"Server administration"} />
        </h3>
        <p className="text-xs text-muted-foreground">
          <Localized
            text={
              "Inventories require server read access. Changes require server control access. Container terminals also require shell access."
            }
          />
        </p>
      </div>
      <div className="flex flex-wrap gap-2">
        <select
          aria-label={t("Administration resource")}
          value={mode}
          disabled={busy}
          className="rounded-md border bg-background p-2 text-sm"
          onChange={(e) => {
            setMode(e.target.value as AdminMode);
            setResult(undefined);
            setLog("");
            setMessage("");
            setPending(undefined);
            setContainer(undefined);
          }}
        >
          {modes
            .filter(
              ([id]) =>
                !(os === "linux" && id === "windows") &&
                !(os === "windows" && id === "systemd"),
            )
            .map(([id, label]) => (
              <option key={id} value={id}>
                {t(label)}
              </option>
            ))}
        </select>
        <Button variant="outline" disabled={busy} onClick={() => void load()}>
          <Localized text={"Load resources"} />
        </Button>
      </div>
      {message && (
        <p role="status" className="text-sm">
          {t(message)}
        </p>
      )}
      {pending && (
        <div className="space-y-2 rounded-md border p-3 text-sm">
          <p>
            <Localized text={"Confirm"} /> {pending.label}?
            {typeof pending.request === "object" &&
              "composeControl" in pending.request &&
              pending.request.composeControl.action === "down" && (
                <span>
                  {" "}
                  <Localized
                    text={"Compose down removes containers and networks."}
                  />
                </span>
              )}
          </p>
          <div className="flex gap-2">
            <Button
              size="sm"
              variant="destructive"
              disabled={busy}
              onClick={() => void confirm()}
            >
              <Localized text={"Confirm"} />
            </Button>
            <Button
              size="sm"
              variant="outline"
              onClick={() => setPending(undefined)}
            >
              <Localized text={"Cancel"} />
            </Button>
          </div>
        </div>
      )}
      {result && typeof result === "object" && "containers" in result && (
        <div className="space-y-2">
          {result.containers.containers.map((item) => (
            <details key={item.id} className="rounded-md border p-3 text-sm">
              <summary className="cursor-pointer font-medium">
                {item.name} · {item.status}
              </summary>
              <p className="my-2 text-xs text-muted-foreground">
                {item.image}
                {item.project && ` · ${item.project}`}
                {item.cpuPercent !== null &&
                  ` · CPU ${item.cpuPercent.toFixed(1)}%`}
                {item.memoryPercent !== null &&
                  ` · Memory ${item.memoryPercent.toFixed(1)}%`}
              </p>
              <div className="flex flex-wrap gap-2">
                {basic.map((action) => (
                  <Button
                    key={action}
                    size="sm"
                    variant="outline"
                    disabled={busy}
                    onClick={() =>
                      control("docker", item.id, item.name, action)
                    }
                  >
                    {t(title(action))}
                  </Button>
                ))}
                <Button
                  size="sm"
                  variant="outline"
                  disabled={busy}
                  onClick={() => void showLog("docker", item.id)}
                >
                  <Localized text={"Logs"} />
                </Button>
                <Button
                  size="sm"
                  variant="outline"
                  disabled={busy || item.state !== "running"}
                  onClick={() => setContainer({ id: item.id, name: item.name })}
                >
                  <Localized text={"Container terminal"} />
                </Button>
              </div>
            </details>
          ))}
          {!result.containers.containers.length && (
            <p className="text-sm text-muted-foreground">
              <Localized text={"No containers found."} />
            </p>
          )}
          {result.containers.truncated && (
            <p className="text-xs text-muted-foreground">
              <Localized text={"Showing the first 128 containers."} />
            </p>
          )}
          {result.containers.usageError && (
            <p role="status" className="text-xs text-destructive">
              {t("Container usage unavailable")} ·{" "}
              {result.containers.usageError}
            </p>
          )}
        </div>
      )}
      {result && typeof result === "object" && "projects" in result && (
        <div className="space-y-2">
          {result.projects.truncated && (
            <p className="text-xs text-muted-foreground">
              <Localized text={"Showing the first 128 projects."} />
            </p>
          )}
          {result.projects.projects.map((project) => (
            <div key={project.name} className="rounded-md border p-3 text-sm">
              <p className="font-medium">
                {project.name} · {project.detail}
              </p>
              <div className="mt-2 flex flex-wrap gap-2">
                {(["start", "stop", "restart", "up", "down"] as const).map(
                  (action) => (
                    <Button
                      key={action}
                      size="sm"
                      variant="outline"
                      disabled={busy}
                      onClick={() =>
                        setPending({
                          label: `${title(action)} ${project.name}`,
                          request: {
                            composeControl: {
                              project: project.name,
                              action,
                              confirmed: true,
                            },
                          },
                        })
                      }
                    >
                      {t(title(action))}
                    </Button>
                  ),
                )}
              </div>
            </div>
          ))}
        </div>
      )}
      {result && typeof result === "object" && "assets" in result && (
        <div className="grid gap-3 sm:grid-cols-2">
          {result.assets.truncated && (
            <p className="text-xs text-muted-foreground">
              {t("Showing up to 128 items per category.")}
            </p>
          )}
          {(["images", "volumes"] as const).map((kind) => (
            <div key={kind} className="rounded-md border p-3 text-sm">
              <p className="font-medium">{title(kind)}</p>
              {result.assets[kind].map((asset, index) => (
                <p
                  key={index}
                  className="break-all text-xs text-muted-foreground"
                >
                  {asset.name} · {asset.detail}
                </p>
              ))}
              {!result.assets[kind].length && (
                <p className="text-xs text-muted-foreground">
                  <Localized text={"None found."} />
                </p>
              )}
            </div>
          ))}
        </div>
      )}
      {result && typeof result === "object" && "services" in result && (
        <div className="max-h-96 space-y-2 overflow-auto">
          {result.services.services.map((service) => (
            <details
              key={service.name}
              className="rounded-md border p-3 text-sm"
            >
              <summary className="cursor-pointer font-medium">
                {service.label || service.name} · {service.state}
              </summary>
              <p className="my-2 break-all text-xs text-muted-foreground">
                {service.name} · {service.startup ?? t("Startup unknown")}
              </p>
              <div className="flex flex-wrap gap-2">
                {[...basic, "enable", "disable"].map((action) => (
                  <Button
                    key={action}
                    size="sm"
                    variant="outline"
                    disabled={busy}
                    onClick={() =>
                      control(
                        mode === "windows" ? "windows" : "systemd",
                        service.name,
                        service.name,
                        action as AdminAction,
                      )
                    }
                  >
                    {t(title(action))}
                  </Button>
                ))}
                {mode === "systemd" && (
                  <Button
                    size="sm"
                    variant="outline"
                    disabled={busy}
                    onClick={() => void showLog("systemd", service.name)}
                  >
                    <Localized text={"Logs"} />
                  </Button>
                )}
              </div>
            </details>
          ))}
          {result.services.truncated && (
            <p className="text-xs text-muted-foreground">
              <Localized text={"Showing the first 128 services."} />
            </p>
          )}
        </div>
      )}
      {result && typeof result === "object" && "tasks" in result && (
        <div className="max-h-96 space-y-2 overflow-auto">
          {result.tasks.tasks.map((task) => (
            <div
              key={task.name}
              className="flex items-center justify-between gap-2 rounded-md border p-3 text-sm"
            >
              <span className="break-all">
                {task.name} · {task.state}
              </span>
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                onClick={() =>
                  setPending({
                    label: task.state.startsWith("Triggers ")
                      ? `Run ${task.state.slice(9)} via ${task.name}`
                      : `Run ${task.name}`,
                    request: { runTask: { name: task.name, confirmed: true } },
                  })
                }
              >
                <Localized text={"Run"} />
              </Button>
            </div>
          ))}
          {result.tasks.truncated && (
            <p className="text-xs text-muted-foreground">
              <Localized text={"Showing the first 128 tasks."} />
            </p>
          )}
        </div>
      )}
      {result && typeof result === "object" && "shortcuts" in result && (
        <div className="space-y-2">
          {result.shortcuts.names.map((name) => (
            <div
              key={name}
              className="flex items-center justify-between gap-2 rounded-md border p-3 text-sm"
            >
              <span>{name}</span>
              <Button
                size="sm"
                variant="outline"
                disabled={busy}
                onClick={() =>
                  setPending({
                    label: `Run host shortcut ${name}`,
                    request: { runShortcut: { name, confirmed: true } },
                  })
                }
              >
                <Localized text={"Run"} />
              </Button>
            </div>
          ))}
          {!result.shortcuts.names.length && (
            <p className="text-sm text-muted-foreground">
              <Localized text={"No host shortcuts configured."} />
            </p>
          )}
        </div>
      )}
      {log && (
        <div className="space-y-2">
          <Button size="sm" variant="ghost" onClick={() => setLog("")}>
            <Localized text={"Close logs"} />
          </Button>
          <pre className="max-h-80 overflow-auto whitespace-pre-wrap break-all rounded-md border bg-muted p-3 text-xs">
            {log}
          </pre>
        </div>
      )}
      {container && (
        <div className="space-y-2 rounded-md border p-3">
          <div className="flex justify-between">
            <p className="text-sm font-medium">
              {t("Container")} · {container.name}
            </p>
            <Button
              size="sm"
              variant="ghost"
              onClick={() => setContainer(undefined)}
            >
              <Localized text={"Close"} />
            </Button>
          </div>
          <Suspense
            fallback={
              <p>
                <Localized text={"Loading terminal…"} />
              </p>
            }
          >
            <TerminalWorkspace
              peer={peer}
              endpoint={endpoint}
              container={container.id}
            />
          </Suspense>
        </div>
      )}
    </div>
  );
}
