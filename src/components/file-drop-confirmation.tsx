import { useEffect, useId, useRef, useState } from "react";
import { useLocale } from "@/hooks/use-locale";
import { invoke } from "@tauri-apps/api/core";
import { Button } from "@/components/ui/button";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import type { FileDestination } from "@/hooks/use-native-file-drop";
import type { Session } from "@/hooks/use-session";
import type { FileDropCopy } from "@/lib/file-drop-copy";
import type { DeviceView } from "@/lib/tauri";
import { relayId } from "@/lib/device-id";

interface FileDropConfirmationProps {
  paths: readonly string[];
  sessions: readonly Session[];
  copy: FileDropCopy;
  cancel: () => void;
  confirm: (target: FileDestination) => void;
  restoreFocus: () => void;
  notice: string;
}

export function FileDropConfirmation({
  paths,
  sessions,
  copy,
  cancel,
  confirm,
  restoreFocus,
  notice,
}: FileDropConfirmationProps) {
  const { t } = useLocale();
  const id = useId();
  const selectRef = useRef<HTMLSelectElement>(null);
  const cancelRef = useRef<HTMLButtonElement>(null);
  const [target, setTarget] = useState<FileDestination | null>(null);
  const [names, setNames] = useState<Map<string, string>>(new Map());
  const [namesUnavailable, setNamesUnavailable] = useState(false);
  const selected =
    target &&
    sessions.find(
      (session) => session.id === target.id && session.peer === target.peer,
    );

  useEffect(() => {
    let active = true;
    void invoke<DeviceView[]>("devices_list").then(
      (devices) => {
        if (active)
          setNames(
            new Map(
              devices
                .filter((device) => device.trusted)
                .map((device) => [device.deviceId, device.name]),
            ),
          );
      },
      () => {
        if (active) setNamesUnavailable(true);
      },
    );
    return () => {
      active = false;
    };
  }, []);

  return (
    <AlertDialog
      open
      onOpenChange={(open) => {
        if (!open) cancel();
      }}
    >
      <AlertDialogContent
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          (sessions.length ? selectRef.current : cancelRef.current)?.focus();
        }}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          restoreFocus();
        }}
      >
        <AlertDialogTitle>{copy.title}</AlertDialogTitle>
        <AlertDialogDescription>{copy.description}</AlertDialogDescription>
        <div className="space-y-2">
          <label htmlFor={id + "-destination"} className="text-sm font-medium">
            {copy.destination}
          </label>
          <select
            id={id + "-destination"}
            ref={selectRef}
            className="w-full rounded-md border bg-background p-2 text-sm focus-visible:outline-2 focus-visible:outline-ring"
            value={selected?.id ?? ""}
            disabled={!sessions.length}
            onChange={(event) => {
              const session = sessions.find(
                (item) => item.id === event.target.value,
              );
              setTarget(
                session ? { id: session.id, peer: session.peer } : null,
              );
            }}
          >
            <option value="">{copy.placeholder}</option>
            {sessions.map((session) => (
              <option key={session.id} value={session.id}>
                {names.get(session.peer) || copy.unknown}
                {" · "}
                {session.display || session.id}
                {" · "}
                {relayId(session.peer)}
                {" · "}
                {session.id}
              </option>
            ))}
          </select>
          {selected && (
            <p className="break-all font-mono text-xs text-muted-foreground">
              {copy.identity}: {relayId(selected.peer)}
            </p>
          )}
          {target && !selected && (
            <p role="alert" className="text-sm text-destructive">
              {copy.changed}
            </p>
          )}
          {!sessions.length && (
            <p role="status" className="text-sm text-muted-foreground">
              {copy.noSessions}
            </p>
          )}
          {namesUnavailable && (
            <p role="status" className="text-xs text-muted-foreground">
              {copy.namesUnavailable}
            </p>
          )}
        </div>
        <div className="space-y-1">
          <p className="text-sm font-medium">
            {copy.files} ({paths.length})
          </p>
          <ul className="max-h-32 list-disc overflow-y-auto pl-5 text-sm text-muted-foreground">
            {paths.map((path, index) => (
              <li key={index} className="break-all">
                {path.split(/[\\/]/).at(-1) || copy.unnamed}
              </li>
            ))}
          </ul>
        </div>
        {notice && (
          <p role="alert" className="text-sm text-destructive">
            {notice}
          </p>
        )}
        <div className="flex flex-wrap justify-end gap-2">
          <AlertDialogCancel asChild>
            <Button ref={cancelRef} variant="outline">
              {t("Cancel")}
            </Button>
          </AlertDialogCancel>
          <Button
            disabled={!selected}
            onClick={() => {
              if (selected) confirm({ id: selected.id, peer: selected.peer });
            }}
          >
            {copy.send}
          </Button>
        </div>
      </AlertDialogContent>
    </AlertDialog>
  );
}
