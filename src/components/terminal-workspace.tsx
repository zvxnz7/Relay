import { Localized } from "@/components/localized";
import { useLocale } from "@/hooks/use-locale";
import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { Terminal } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import "@xterm/xterm/css/xterm.css";
import { Button } from "@/components/ui/button";
import { errorMessage } from "@/lib/tauri";
import { terminalChunks } from "@/lib/terminal";
import { useAdminStore } from "@/hooks/use-admin-workspace";
import { validShortcut } from "@/lib/admin-workspace";

type Shell = "default" | "powerShell" | "commandPrompt" | "bash";
type Tab = { id: number; title: string; ended?: string };
type Output = { id: number; data: number[] };
type Ended = { id: number; message: string };
type Register = (id: number, terminal: Terminal | null) => void;

function tokenColor(element: HTMLElement, token: string): string {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 1;
  const context = canvas.getContext("2d");
  if (!context) return "";
  context.fillStyle = getComputedStyle(element).getPropertyValue(token).trim();
  context.fillRect(0, 0, 1, 1);
  const pixel = context.getImageData(0, 0, 1, 1).data;
  return (
    "#" +
    Array.from(pixel.slice(0, 3), (n) => n.toString(16).padStart(2, "0")).join(
      "",
    )
  );
}

function TerminalView({
  id,
  visible,
  register,
  onError,
}: {
  id: number;
  visible: boolean;
  register: Register;
  onError: (message: string) => void;
}) {
  const element = useRef<HTMLDivElement>(null);
  const fit = useRef<FitAddon | null>(null);
  const terminal = useRef<Terminal | null>(null);
  const queue = useRef<Promise<void>>(Promise.resolve());

  useEffect(() => {
    const host = element.current;
    if (!host) return;
    const term = new Terminal({
      fontFamily: "Cascadia Code, ui-monospace, monospace",
      fontSize: 13,
      scrollback: 3000,
    });
    const addon = new FitAddon();
    term.loadAddon(addon);
    const theme = () => {
      term.options.theme = {
        background: tokenColor(host, "--background"),
        foreground: tokenColor(host, "--foreground"),
        cursor: tokenColor(host, "--primary"),
        selectionBackground: tokenColor(host, "--muted"),
      };
    };
    theme();
    term.open(host);
    terminal.current = term;
    fit.current = addon;
    const send = (command: string, args: Record<string, unknown>) => {
      queue.current = queue.current
        .then(() => invoke<void>(command, { id, ...args }))
        .catch((e: unknown) => onError(errorMessage(e)));
    };
    const input = term.onData((data) => {
      for (const chunk of terminalChunks(data))
        send("terminal_send", { data: chunk });
    });
    const resize = term.onResize(({ rows, cols }) => {
      if (rows <= 300 && cols <= 500) send("terminal_resize", { rows, cols });
    });
    register(id, term);
    const observer = new ResizeObserver(() => {
      if (host.clientWidth && host.clientHeight) addon.fit();
    });
    observer.observe(host);
    const appearance = new MutationObserver(theme);
    appearance.observe(document.documentElement, {
      attributes: true,
      attributeFilter: ["class"],
    });
    return () => {
      appearance.disconnect();
      observer.disconnect();
      input.dispose();
      resize.dispose();
      register(id, null);
      terminal.current = null;
      fit.current = null;
      term.dispose();
    };
  }, [id, register, onError]);

  useEffect(() => {
    if (!visible) return;
    const frame = requestAnimationFrame(() => {
      if (element.current?.clientWidth && element.current.clientHeight)
        fit.current?.fit();
      terminal.current?.focus();
    });
    return () => cancelAnimationFrame(frame);
  }, [visible]);

  return (
    <div
      hidden={!visible}
      ref={element}
      className="h-80 w-full overflow-hidden rounded-md border p-2"
    />
  );
}

interface TerminalWorkspaceProps {
  peer: string;
  endpoint: string;
  os?: string;
  container?: string;
}

export function TerminalWorkspace(props: TerminalWorkspaceProps) {
  return (
    <TerminalWorkspaceSession
      key={props.peer + "|" + props.endpoint + "|" + (props.container ?? "")}
      {...props}
    />
  );
}

function TerminalWorkspaceSession({
  peer,
  endpoint,
  os,
  container,
}: TerminalWorkspaceProps) {
  const { t } = useLocale();
  const shortcuts = useAdminStore((state) => state.workspace.shortcuts);
  const [shortcut, setShortcut] = useState("");
  const [confirmShortcut, setConfirmShortcut] = useState(false);
  const [tabs, setTabs] = useState<Tab[]>([]);
  const [active, setActive] = useState<number>();
  const [shell, setShell] = useState<Shell>("default");
  const [ready, setReady] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const mounted = useRef(false);
  const live = useRef(new Set<number>());
  const views = useRef(new Map<number, Terminal>());
  const pending = useRef(new Map<number, number[][]>());
  const ended = useRef(new Map<number, string>());
  const nextTitle = useRef(1);

  useEffect(() => {
    mounted.current = true;
    const liveSessions = live.current;
    const buffered = pending.current;
    const closed = ended.current;
    let disposed = false;
    const stops: (() => void)[] = [];
    async function subscribe() {
      try {
        const subscriptions = await Promise.all([
          listen<Output>("terminal-output", ({ payload }) => {
            const view = views.current.get(payload.id);
            if (view) view.write(Uint8Array.from(payload.data));
            else {
              const chunks = pending.current.get(payload.id) ?? [];
              if (
                chunks.reduce((n, c) => n + c.length, 0) +
                  payload.data.length <=
                  65536 &&
                pending.current.size < 8
              ) {
                chunks.push(payload.data);
                pending.current.set(payload.id, chunks);
              }
            }
          }),
          listen<Ended>("terminal-ended", ({ payload }) => {
            live.current.delete(payload.id);
            ended.current.set(payload.id, payload.message);
            setTabs((old) =>
              old.map((t) =>
                t.id === payload.id ? { ...t, ended: payload.message } : t,
              ),
            );
          }),
        ]);
        if (disposed) subscriptions.forEach((stop) => stop());
        else {
          stops.push(...subscriptions);
          setReady(true);
        }
      } catch (e) {
        if (!disposed) setMessage(errorMessage(e));
      }
    }
    void subscribe();
    return () => {
      disposed = true;
      mounted.current = false;
      stops.forEach((stop) => stop());
      for (const id of liveSessions) {
        void invoke("terminal_stop", { id }).catch(() => undefined);
      }
      liveSessions.clear();
      buffered.clear();
      closed.clear();
    };
  }, []);

  const register = useCallback<Register>((id, view) => {
    if (!view) {
      views.current.delete(id);
      return;
    }
    views.current.set(id, view);
    for (const data of pending.current.get(id) ?? [])
      view.write(Uint8Array.from(data));
    pending.current.delete(id);
  }, []);

  async function open() {
    setBusy(true);
    setMessage("");
    try {
      const id = await invoke<number>("terminal_start", {
        peer,
        endpoint,
        shell,
        ...(container ? { container } : {}),
        rows: 24,
        cols: 80,
      });
      if (!mounted.current) {
        await invoke("terminal_stop", { id });
        return;
      }
      const end = ended.current.get(id);
      if (!end) live.current.add(id);
      const title = "Terminal " + nextTitle.current++;
      setTabs((old) => [...old, { id, title, ended: end }]);
      setActive(id);
    } catch (e) {
      if (mounted.current) setMessage(errorMessage(e));
    } finally {
      if (mounted.current) setBusy(false);
    }
  }

  async function close(id: number) {
    try {
      if (live.current.has(id)) await invoke("terminal_stop", { id });
      live.current.delete(id);
      ended.current.delete(id);
      pending.current.delete(id);
      const remaining = tabs.filter((tab) => tab.id !== id);
      setTabs(remaining);
      if (active === id) setActive(remaining.at(-1)?.id);
    } catch (e) {
      setMessage(errorMessage(e));
    }
  }

  async function runShortcut() {
    const command = shortcuts.find((item) => item.id === shortcut);
    if (
      active === undefined ||
      !live.current.has(active) ||
      !command ||
      !validShortcut(command.label, command.command)
    )
      return;
    setMessage("");
    try {
      await invoke("terminal_send", {
        id: active,
        data: command.command + "\r",
      });
      setConfirmShortcut(false);
    } catch (error) {
      setMessage(errorMessage(error));
    }
  }

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        {!container && (
          <select
            aria-label={t("Terminal shell")}
            value={shell}
            onChange={(e) => setShell(e.target.value as Shell)}
            className="rounded-md border bg-background p-2 text-sm"
          >
            <option value="default">{t("Default shell")}</option>
            {os === "windows" && (
              <>
                <option value="powerShell">PowerShell</option>
                <option value="commandPrompt">{t("Command Prompt")}</option>
              </>
            )}
            {os === "linux" && <option value="bash">Bash</option>}
          </select>
        )}
        <Button
          disabled={!ready || busy || tabs.length >= 8}
          onClick={() => void open()}
        >
          <Localized text={"Open terminal"} />
        </Button>
      </div>
      {tabs.length > 0 && (
        <div className="flex flex-wrap gap-2" aria-label={t("Terminal tabs")}>
          {tabs.map((tab) => (
            <div key={tab.id} className="flex items-center gap-1">
              <Button
                variant={active === tab.id ? "secondary" : "outline"}
                onClick={() => setActive(tab.id)}
              >
                {tab.title}
              </Button>
              <Button
                variant="ghost"
                aria-label={`Close ${tab.title}`}
                onClick={() => void close(tab.id)}
              >
                ×
              </Button>
            </div>
          ))}
        </div>
      )}
      {shortcuts.length > 0 &&
        active !== undefined &&
        tabs.some((tab) => tab.id === active && !tab.ended) && (
          <div className="space-y-2 rounded-md border p-3 text-sm">
            <label className="flex flex-wrap items-center gap-2">
              <span>
                <Localized text={"Terminal shortcut"} />
              </span>
              <select
                className="rounded-md border bg-background p-2"
                value={shortcut}
                onChange={(e) => {
                  setShortcut(e.target.value);
                  setConfirmShortcut(false);
                }}
              >
                <option value="">{t("Select a command")}</option>
                {shortcuts.map((item) => (
                  <option key={item.id} value={item.id}>
                    {item.label}
                  </option>
                ))}
              </select>
              <Button
                size="sm"
                variant="outline"
                disabled={!shortcut}
                onClick={() => setConfirmShortcut(true)}
              >
                <Localized text={"Review command"} />
              </Button>
            </label>
            {confirmShortcut && (
              <div className="space-y-2">
                <p>
                  <Localized
                    text={"Run this command on the selected remote computer?"}
                  />
                </p>
                <code className="block break-all">
                  {shortcuts.find((item) => item.id === shortcut)?.command}
                </code>
                <div className="flex gap-2">
                  <Button size="sm" onClick={() => void runShortcut()}>
                    <Localized text={"Run command"} />
                  </Button>
                  <Button
                    size="sm"
                    variant="outline"
                    onClick={() => setConfirmShortcut(false)}
                  >
                    <Localized text={"Cancel"} />
                  </Button>
                </div>
              </div>
            )}
          </div>
        )}
      {tabs.map((tab) => (
        <div key={tab.id} hidden={active !== tab.id}>
          <TerminalView
            id={tab.id}
            visible={active === tab.id}
            register={register}
            onError={setMessage}
          />
          {tab.ended && (
            <p className="text-sm text-muted-foreground">{tab.ended}</p>
          )}
        </div>
      ))}
      {message && (
        <p role="status" className="text-sm text-destructive">
          {t(message)}
        </p>
      )}
    </div>
  );
}
