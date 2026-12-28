import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type RefObject,
} from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import type { Session } from "@/hooks/use-session";
import type { FileDropCopy } from "@/lib/file-drop-copy";
import { errorMessage } from "@/lib/tauri";

export interface FileDestination {
  id: string;
  peer: string;
}

interface NativeDropOptions {
  sessions: readonly Session[];
  zone: RefObject<HTMLDivElement | null>;
  copy: FileDropCopy;
  setMessage: (message: string) => void;
  setFailure: (message: string) => void;
}

function available(sessions: readonly Session[], target: FileDestination) {
  return sessions.some(
    (session) =>
      session.id === target.id &&
      session.peer === target.peer &&
      session.phase === "connected" &&
      session.files &&
      !session.host,
  );
}

/** Queue native selections only to the peer explicitly identified by the UI. */
export function useNativeFileDrop({
  sessions,
  zone,
  copy,
  setMessage,
  setFailure,
}: NativeDropOptions) {
  const sessionsRef = useRef(sessions);
  const pendingRef = useRef<string[] | null>(null);
  const sendingRef = useRef(false);
  const [paths, setPaths] = useState<string[] | null>(null);
  const [notice, setNotice] = useState("");

  useLayoutEffect(() => {
    sessionsRef.current = sessions;
  }, [sessions]);

  const send = useCallback(
    async (target: FileDestination, selection: string[]) => {
      if (!available(sessionsRef.current, target)) {
        setFailure(copy.changed);
        return;
      }
      if (sendingRef.current) {
        setFailure(copy.alreadySending);
        return;
      }
      sendingRef.current = true;
      setFailure("");
      setMessage("");
      try {
        await invoke("session_send_files", {
          id: target.id,
          expectedPeer: target.peer,
          paths: selection,
        });
        setMessage(copy.queued);
      } catch (error) {
        const message = errorMessage(error);
        setFailure(
          message.endsWith(
            "File destination changed. Select the destination again.",
          ) || message.endsWith("Session no longer exists")
            ? copy.changed
            : message.endsWith(
                  "The selected session no longer allows file transfers",
                )
              ? copy.unavailable
              : message,
        );
      } finally {
        sendingRef.current = false;
      }
    },
    [copy, setFailure, setMessage],
  );

  const cancel = useCallback(() => {
    pendingRef.current = null;
    setPaths(null);
    setNotice("");
  }, []);

  const confirm = useCallback(
    (target: FileDestination) => {
      const selection = pendingRef.current;
      if (!selection) return;
      if (!available(sessionsRef.current, target)) {
        setNotice(copy.changed);
        return;
      }
      cancel();
      void send(target, selection);
    },
    [cancel, copy, send],
  );

  useEffect(() => {
    if (!isTauri()) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type !== "drop" || !zone.current) return;
        const rect = zone.current.getBoundingClientRect();
        const scale = window.devicePixelRatio || 1;
        const x = event.payload.position.x / scale;
        const y = event.payload.position.y / scale;
        if (x < rect.left || x > rect.right || y < rect.top || y > rect.bottom)
          return;
        if (pendingRef.current) {
          setNotice(copy.alreadyWaiting);
          return;
        }
        const selection = event.payload.paths;
        if (
          !selection.length ||
          selection.length > 16 ||
          selection.some((path) => !path.trim())
        ) {
          setFailure(copy.invalid);
          return;
        }
        if (sendingRef.current) {
          setFailure(copy.alreadySending);
          return;
        }
        const eligible = sessionsRef.current.filter(
          (session) =>
            session.phase === "connected" &&
            session.files &&
            !session.host &&
            session.peer,
        );
        if (!eligible.length) {
          setFailure(copy.noSessions);
          return;
        }
        setFailure("");
        setMessage("");
        if (eligible.length === 1) {
          const session = eligible[0]!;
          void send({ id: session.id, peer: session.peer }, selection);
          return;
        }
        pendingRef.current = [...selection];
        setNotice("");
        setPaths(pendingRef.current);
      })
      .then(
        (stop) => {
          if (disposed) stop();
          else unlisten = stop;
        },
        (error: unknown) => {
          if (!disposed) setFailure(errorMessage(error));
        },
      );
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [copy, send, setFailure, setMessage, zone]);

  return { paths, notice, cancel, confirm };
}
