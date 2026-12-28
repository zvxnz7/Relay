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
  id: string;
  listenPort?: number | null;
  remotePort?: number | null;
  phase: "idle" | "connecting" | "connected" | "error";
  fingerprint: string;
  host: boolean;
  peer: string;
  display: string;
  control: boolean;
  gamepad?: boolean;
  clipboard: boolean;
  clipboardFiles: boolean;
  files: boolean;
  audio: boolean;
  microphone: boolean;
  frames: number;
  windowed?: boolean;
  videoFps?: number | null;
  captureTargetFps?: number | null;
  encodeMs?: number | null;
  decodeMs?: number | null;
  presentMs?: number | null;
  detail: string;
  transfer: string;
  internetTicket?: string | null;
  videoBitrate?: number | null;
  audioBitrate?: number | null;
  audioBufferMs?: number | null;
  audioPlayoutMs?: number | null;
  audioError?: string | null;
  microphoneBitrate?: number | null;
  path?: {
    kind: string;
    rttMs: number | null;
    uploadBytesPerSecond: number;
    downloadBytesPerSecond: number;
  } | null;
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
  const [sessions, setSessions] = useState<Session[]>();
  const [selectedId, selectSession] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const serial = useRef(0);
  const refresh = useCallback(async () => {
    const id = ++serial.current;
    try {
      const current = await invoke<Session[]>("sessions_list");
      if (serial.current === id) {
        // Keep the shell stable during idle polls, including an empty host list.
        setSessions((previous) =>
          previous?.length === 0 && current.length === 0 ? previous : current,
        );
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
  const live = (sessions ?? []).filter(
    (s) => s.phase === "connected" || s.phase === "connecting",
  );
  const session =
    sessions === undefined
      ? undefined
      : (live.find((s) => s.id === selectedId) ??
        live[0] ??
        sessions[0] ??
        idleSession);
  return {
    session,
    sessions: sessions ?? [],
    live,
    selectSession,
    refresh,
    error: error || failure,
    busy,
    run,
    active: live.length > 0,
  };
}
const idleSession: Session = {
  id: "",
  phase: "idle",
  fingerprint: "",
  host: false,
  peer: "",
  display: "",
  control: false,
  gamepad: false,
  clipboard: false,
  clipboardFiles: false,
  files: false,
  audio: false,
  microphone: false,
  frames: 0,
  detail: "",
  transfer: "",
};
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
    const refresh = () => {
      invoke<MonitorOption[]>("session_displays").then(
        (data) => {
          if (live) setState({ status: "ready", data });
        },
        (e) => {
          if (live) setState({ status: "error", message: errorMessage(e) });
        },
      );
    };
    refresh();
    const timer = setInterval(refresh, 5000);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, []);
  return state;
}
