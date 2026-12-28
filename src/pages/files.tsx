import { Localized } from "@/components/localized";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";
import { Link } from "react-router-dom";
import {
  ArrowDownToLine,
  Folder,
  FolderOpen,
  GripVertical,
  Trash2,
  Upload,
} from "lucide-react";
import { PageHeader } from "@/components/layout/page-header";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  Card,
  CardHeader,
  CardTitle,
  CardDescription,
  CardContent,
} from "@/components/ui/card";
import { useSession } from "@/hooks/use-session";
import { useLocale } from "@/hooks/use-locale";
import { useNativeFileDrop } from "@/hooks/use-native-file-drop";
import { FileDropConfirmation } from "@/components/file-drop-confirmation";
import { fileDropCopy } from "@/lib/file-drop-copy";
import { errorMessage } from "@/lib/tauri";
import { relayId } from "@/lib/device-id";

interface Library {
  id: string;
  name: string;
  path: string;
}
interface RemoteLibrary {
  id: string;
  name: string;
}
interface Entry {
  path: string;
  directory: boolean;
  size: number;
}
interface Page {
  entries: Entry[];
  total: number;
}
type Response =
  | { kind: "libraries"; libraries: RemoteLibrary[] }
  | { kind: "page"; page: Page }
  | { kind: "downloaded"; path: string };

function sizeLabel(size: number) {
  return size < 1024
    ? `${size} B`
    : size < 1024 ** 2
      ? `${(size / 1024).toFixed(1)} KiB`
      : `${(size / 1024 ** 2).toFixed(1)} MiB`;
}

export function FilesPage() {
  const { live, run, error: sessionError } = useSession();
  const { locale, t } = useLocale();
  const copy = fileDropCopy(locale);
  const controllers = useMemo(
    () =>
      live.filter(
        (s) => s.phase === "connected" && s.files && !s.host && Boolean(s.peer),
      ),
    [live],
  );
  const [selected, setSelected] = useState("");
  const session = controllers.find((s) => s.id === selected) ?? controllers[0];
  const [local, setLocal] = useState<Library[]>([]);
  const [name, setName] = useState("");
  const [folder, setFolder] = useState("");
  const [file, setFile] = useState<{
    path: string;
    id: string;
    peer: string;
  } | null>(null);
  const [libraries, setLibraries] = useState<RemoteLibrary[]>([]);
  const [library, setLibrary] = useState("");
  const [path, setPath] = useState("");
  const [offset, setOffset] = useState(0);
  const [page, setPage] = useState<Page>();
  const [message, setMessage] = useState("");
  const [failure, setFailure] = useState("");
  const [busy, setBusy] = useState(false);
  const [downloads, setDownloads] = useState<Record<string, string>>({});
  const dropZone = useRef<HTMLDivElement>(null);
  const sessionId = session?.id;
  const fileForSession =
    file && file.id === session?.id && file.peer === session.peer
      ? file.path
      : "";
  const drop = useNativeFileDrop({
    sessions: controllers,
    zone: dropZone,
    copy,
    setMessage,
    setFailure,
  });

  const loadLocal = useCallback(async () => {
    try {
      setLocal(await invoke<Library[]>("libraries_list"));
    } catch (e) {
      setFailure(errorMessage(e));
    }
  }, []);
  useEffect(() => {
    const timer = setTimeout(() => void loadLocal(), 0);
    return () => clearTimeout(timer);
  }, [loadLocal]);

  useEffect(() => {
    let active = true;
    const timer = setTimeout(() => {
      setPage(undefined);
      if (!sessionId) {
        setLibraries([]);
        return;
      }
      const query = library
        ? { kind: "browse", id: library, path, offset }
        : { kind: "list" };
      invoke<Response>("library_request", {
        id: sessionId,
        request: query,
      }).then(
        (result) => {
          if (!active) return;
          if (result.kind === "libraries") setLibraries(result.libraries);
          if (result.kind === "page") setPage(result.page);
        },
        (e) => {
          if (active) setFailure(errorMessage(e));
        },
      );
    }, 0);
    return () => {
      active = false;
      clearTimeout(timer);
    };
  }, [sessionId, library, path, offset]);

  async function action(work: () => Promise<void>) {
    setBusy(true);
    setFailure("");
    setMessage("");
    try {
      await work();
    } catch (e) {
      setFailure(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }
  function chooseLibrary(id: string) {
    setLibrary(id);
    setPath("");
    setOffset(0);
    setFailure("");
  }
  function navigate(next: string) {
    setPath(next);
    setOffset(0);
  }

  return (
    <div className="flex min-h-full flex-col">
      <PageHeader title="Files" />
      <div className="grid gap-4 p-6 xl:grid-cols-2">
        <Card>
          <CardHeader>
            <CardTitle>
              <Localized text={"Remote files"} />
            </CardTitle>
            <CardDescription>
              <Localized
                text={
                  "Browse folders the host has explicitly shared. Downloads go to Relay Inbox."
                }
              />
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            {!session ? (
              <p className="text-sm text-muted-foreground">
                <Localized
                  text={
                    "Connect a desktop with file exchange enabled to browse its libraries."
                  }
                />{" "}
                <Link className="underline" to="/remote-desktop">
                  <Localized text={"Remote Desktop"} />
                </Link>
              </p>
            ) : (
              <>
                <select
                  aria-label={copy.sessionLabel}
                  className="w-full rounded-md border bg-background p-2 text-sm"
                  value={session.id}
                  onChange={(e) => {
                    setSelected(e.target.value);
                    setFile(null);
                    chooseLibrary("");
                    setLibraries([]);
                  }}
                >
                  {controllers.map((s) => (
                    <option key={s.id} value={s.id}>
                      {relayId(s.peer)}
                    </option>
                  ))}
                </select>
                <div className="flex flex-wrap gap-2">
                  <Button variant="outline" onClick={() => chooseLibrary("")}>
                    <Localized text={"Libraries"} />
                  </Button>
                  {library && (
                    <Button variant="outline" onClick={() => navigate("")}>
                      <Localized text={"Root"} />
                    </Button>
                  )}
                  {path && (
                    <Button
                      variant="outline"
                      onClick={() =>
                        navigate(path.split("/").slice(0, -1).join("/"))
                      }
                    >
                      <Localized text={"Parent folder"} />
                    </Button>
                  )}
                </div>
                {!library ? (
                  libraries.length ? (
                    libraries.map((l) => (
                      <Button
                        key={l.id}
                        variant="outline"
                        className="w-full justify-start"
                        onClick={() => chooseLibrary(l.id)}
                      >
                        <FolderOpen /> {l.name}
                      </Button>
                    ))
                  ) : (
                    <p className="text-sm text-muted-foreground">
                      <Localized text={"The host has no shared libraries."} />
                    </p>
                  )
                ) : (
                  <>
                    <p className="break-all text-sm text-muted-foreground">
                      {libraries.find((l) => l.id === library)?.name} / {path}
                    </p>
                    {!page ? (
                      <p className="text-sm">
                        <Localized text={"Loading folder…"} />
                      </p>
                    ) : page.entries.length ? (
                      page.entries.map((entry) => (
                        <div
                          key={entry.path}
                          className="flex items-center justify-between gap-2 border-b py-2 text-sm"
                        >
                          <span className="min-w-0 break-all">
                            {entry.directory ? (
                              <Folder className="mr-1 inline size-4" />
                            ) : null}
                            {entry.path.split("/").at(-1)}
                            {!entry.directory && (
                              <span className="ml-2 text-xs text-muted-foreground">
                                {sizeLabel(entry.size)}
                              </span>
                            )}
                          </span>
                          {entry.directory ? (
                            <Button
                              variant="outline"
                              onClick={() => navigate(entry.path)}
                            >
                              <Localized text={"Open"} />
                            </Button>
                          ) : (
                            <div className="flex shrink-0 gap-2">
                              {downloads[
                                `${session.id}:${library}:${entry.path}`
                              ] &&
                                isTauri() && (
                                  <Button
                                    type="button"
                                    variant="outline"
                                    aria-label={`${copy.dragDownloaded} ${entry.path}`}
                                    onPointerDown={(event) => {
                                      if (event.button !== 0) return;
                                      event.preventDefault();
                                      const downloaded =
                                        downloads[
                                          `${session.id}:${library}:${entry.path}`
                                        ];
                                      if (downloaded) {
                                        void invoke("drag_downloaded", {
                                          path: downloaded,
                                        }).catch((cause: unknown) =>
                                          setFailure(errorMessage(cause)),
                                        );
                                      }
                                    }}
                                  >
                                    <GripVertical /> {copy.dragFile}
                                  </Button>
                                )}
                              <Button
                                variant="outline"
                                disabled={busy}
                                onClick={() =>
                                  void action(async () => {
                                    const result = await invoke<Response>(
                                      "library_request",
                                      {
                                        id: session.id,
                                        request: {
                                          kind: "download",
                                          id: library,
                                          path: entry.path,
                                        },
                                      },
                                    );
                                    if (result.kind === "downloaded") {
                                      setMessage(`Downloaded ${result.path}`);
                                      setDownloads((current) => ({
                                        ...current,
                                        [`${session.id}:${library}:${entry.path}`]:
                                          result.path,
                                      }));
                                    }
                                  })
                                }
                              >
                                <ArrowDownToLine />{" "}
                                <Localized text={"Download"} />
                              </Button>
                            </div>
                          )}
                        </div>
                      ))
                    ) : (
                      <p className="text-sm text-muted-foreground">
                        <Localized text={"This folder is empty."} />
                      </p>
                    )}
                    {page && (
                      <div className="flex gap-2">
                        <Button
                          variant="outline"
                          disabled={offset === 0}
                          onClick={() => setOffset(Math.max(0, offset - 128))}
                        >
                          <Localized text={"Previous"} />
                        </Button>
                        <Button
                          variant="outline"
                          disabled={offset + 128 >= page.total}
                          onClick={() => setOffset(offset + 128)}
                        >
                          <Localized text={"Next"} />
                        </Button>
                      </div>
                    )}
                  </>
                )}
                <div
                  ref={dropZone}
                  role="region"
                  aria-label={copy.dropZone}
                  tabIndex={-1}
                  className="space-y-2 rounded-lg border border-dashed p-4 focus-visible:outline-2 focus-visible:outline-ring"
                >
                  <p className="text-sm text-muted-foreground">
                    <Upload className="mr-1 inline size-4" />{" "}
                    <Localized
                      text={
                        "Drop up to 16 local files here or enter an absolute path."
                      }
                    />
                  </p>
                  <Input
                    aria-label={copy.pathLabel}
                    placeholder={copy.pathPlaceholder}
                    value={fileForSession}
                    onChange={(e) =>
                      setFile({
                        path: e.target.value,
                        id: session.id,
                        peer: session.peer,
                      })
                    }
                  />
                  <Button
                    disabled={!fileForSession.trim() || busy}
                    onClick={() =>
                      void action(async () => {
                        if (
                          await run("session_send_file", {
                            id: session.id,
                            expectedPeer: session.peer,
                            path: fileForSession.trim(),
                          })
                        ) {
                          setFile(null);
                          setMessage(copy.fileQueued);
                        }
                      })
                    }
                  >
                    <Localized text={"Send file"} />
                  </Button>
                </div>
                <p
                  role="status"
                  className="break-all text-sm text-muted-foreground"
                >
                  {session.transfer}
                </p>
              </>
            )}
          </CardContent>
        </Card>
        <Card>
          <CardHeader>
            <CardTitle>
              <Localized text={"Shared libraries on this computer"} />
            </CardTitle>
            <CardDescription>
              <Localized
                text={
                  "Grant paired desktop sessions read-only access to selected folders. Removing a library revokes access."
                }
              />
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            {local.map((l) => (
              <div
                key={l.id}
                className="flex items-center justify-between gap-2 border-b pb-2"
              >
                <div className="min-w-0">
                  <p className="text-sm font-medium">{l.name}</p>
                  <p className="break-all text-xs text-muted-foreground">
                    {l.path}
                  </p>
                </div>
                <Button
                  variant="outline"
                  aria-label={`Remove ${l.name}`}
                  disabled={busy}
                  onClick={() =>
                    void action(async () => {
                      await invoke("libraries_remove", { id: l.id });
                      await loadLocal();
                    })
                  }
                >
                  <Trash2 />
                </Button>
              </div>
            ))}
            {!local.length && (
              <p className="text-sm text-muted-foreground">
                <Localized text={"No folders are shared."} />
              </p>
            )}
            <Input
              aria-label={t("Library name")}
              placeholder={t("Library name")}
              value={name}
              onChange={(e) => setName(e.target.value)}
            />
            <Input
              aria-label={t("Absolute folder path")}
              placeholder={t("Absolute folder path")}
              value={folder}
              onChange={(e) => setFolder(e.target.value)}
            />
            <Button
              disabled={!name.trim() || !folder.trim() || busy}
              onClick={() =>
                void action(async () => {
                  await invoke("libraries_add", {
                    name: name.trim(),
                    path: folder.trim(),
                  });
                  setName("");
                  setFolder("");
                  await loadLocal();
                })
              }
            >
              <Localized text={"Share folder"} />
            </Button>
          </CardContent>
        </Card>
      </div>
      {drop.paths && (
        <FileDropConfirmation
          paths={drop.paths}
          sessions={controllers}
          copy={copy}
          cancel={drop.cancel}
          confirm={drop.confirm}
          notice={drop.notice}
          restoreFocus={() =>
            (
              dropZone.current ?? document.getElementById("main-content")
            )?.focus()
          }
        />
      )}
      {failure || sessionError ? (
        <p role="alert" className="break-all px-6 text-sm text-destructive">
          {failure || sessionError}
        </p>
      ) : (
        <p role="status" className="px-6 text-sm text-muted-foreground">
          {message}
        </p>
      )}
    </div>
  );
}
