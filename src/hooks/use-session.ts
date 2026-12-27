import {
  createContext,
  useContext,
  useState,
  useEffect,
  useCallback,
  useRef,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { errorMessage } from "@/lib/tauri";

export interface Session {
  phase: "idle" | "connecting" | "connected" | "error";
  fingerprint: string;
  host: boolean;
  peer: string;
  display: string;
  control: boolean;
  clipboard: boolean;
  files: boolean;
  audio: boolean;
  frames: number;
  detail: string;
  transfer: string;
}
export interface MonitorOption {
  id: string;
  label: string;
  x: number;
  y: number;
  width: number;
  height: number;
}
export function useSessionManager() {
  const [session, setSession] = useState<Session>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const serial = useRef(0);
  const refresh = useCallback(async () => {
    const id = ++serial.current;
    try {
      const current = await invoke<Session>("session_status");
      if (serial.current === id) {
        setSession(current);
        setError("");
      }
    } catch (e) {
      if (serial.current === id) setError(errorMessage(e));
    }
  }, []);
  useEffect(() => {
    const initial = setTimeout(refresh, 0);
    const timer = setInterval(refresh, 1000);
    return () => {
      clearTimeout(initial);
      clearInterval(timer);
    };
  }, [refresh]);
  const [failure, setFailure] = useState("");
  async function run(
    command: "session_start" | "session_stop" | "session_send_file",
    args?: Record<string, unknown>,
  ) {
    setBusy(true);
    setFailure("");
    try {
      await invoke(command, args);
      await refresh();
      return true;
    } catch (e) {
      setFailure(errorMessage(e));
      return false;
    } finally {
      setBusy(false);
    }
  }
  const active =
    session?.phase === "connected" || session?.phase === "connecting";
  return { session, error: error || failure, busy, run, active };
}
export const SessionContext = createContext<ReturnType<
  typeof useSessionManager
> | null>(null);
export function useSession() {
  const context = useContext(SessionContext);
  if (!context) throw new Error("Missing session provider");
  return context;
}

export function useSessionDisplays() {
  const [state, setState] = useState<
    | { status: "loading" }
    | { status: "ready"; data: MonitorOption[] }
    | { status: "error"; message: string }
  >({ status: "loading" });
  useEffect(() => {
    let live = true;
    invoke<MonitorOption[]>("session_displays").then(
      (data) => {
        if (live) setState({ status: "ready", data });
      },
      (e) => {
        if (live) setState({ status: "error", message: errorMessage(e) });
      },
    );
    return () => {
      live = false;
    };
  }, []);
  return state;
}
