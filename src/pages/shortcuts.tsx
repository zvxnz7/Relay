import { Localized } from "@/components/localized";
import { useEffect, useState } from "react";
import { ArrowLeftRight, Keyboard } from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { PageHeader } from "@/components/layout/page-header";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Kbd } from "@/components/ui/kbd";
import { errorMessage, isTauri } from "@/lib/tauri";

interface Bindings {
  next: string;
  previous: string;
}

interface ShortcutStatus {
  bindings: Bindings;
  supported: boolean;
  registered: boolean;
  error: string | null;
}

const DEFAULTS: Bindings = {
  next: "Control+Alt+F9",
  previous: "Control+Alt+F10",
};

const OPTIONS = [false, true].flatMap((shift) =>
  Array.from(
    { length: 11 },
    (_, i) => `Control+Alt+${shift ? "Shift+" : ""}F${i + 1}`,
  ),
);

/** Global monitor switching is available on Windows controllers. */
export function ShortcutsPage() {
  const [status, setStatus] = useState<ShortcutStatus | null>(null);
  const [bindings, setBindings] = useState<Bindings>(DEFAULTS);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    void invoke<ShortcutStatus>("shortcuts_get")
      .then((result) => {
        if (active) {
          setStatus(result);
          setBindings(result.bindings);
        }
      })
      .catch((cause: unknown) => {
        if (active) setError(errorMessage(cause));
      });
    return () => {
      active = false;
    };
  }, []);

  async function save() {
    setSaving(true);
    setError(null);
    try {
      const result = await invoke<ShortcutStatus>("shortcuts_set", {
        bindings,
      });
      setStatus(result);
    } catch (cause) {
      setError(errorMessage(cause));
      try {
        setStatus(await invoke<ShortcutStatus>("shortcuts_get"));
      } catch {
        setError("Could not refresh shortcut registration status.");
      }
    } finally {
      setSaving(false);
    }
  }

  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Shortcuts"
        description="Switch input between assigned remote monitors."
      />
      <div className="max-w-2xl space-y-4 p-6">
        <Card>
          <CardContent className="space-y-4 py-4">
            <div className="flex items-center gap-2 font-medium">
              <ArrowLeftRight className="size-4 text-primary" aria-hidden />
              <Localized text={"Monitor switching"} />
            </div>
            {(["next", "previous"] as const).map((direction) => (
              <label
                key={direction}
                className="flex items-center justify-between gap-3 text-sm"
              >
                {direction === "next"
                  ? "Next assigned monitor"
                  : "Previous assigned monitor"}
                <select
                  className="h-8 rounded-lg border border-input bg-background px-2 text-sm"
                  value={bindings[direction]}
                  disabled={!status?.supported || saving}
                  onChange={(event) =>
                    setBindings({
                      ...bindings,
                      [direction]: event.target.value,
                    })
                  }
                >
                  {OPTIONS.map((option) => (
                    <option key={option} value={option}>
                      {option.replace("Control", "Ctrl").replaceAll("+", " + ")}
                    </option>
                  ))}
                </select>
              </label>
            ))}
            <div className="flex gap-2">
              <Button
                disabled={
                  !status?.supported ||
                  saving ||
                  bindings.next === bindings.previous
                }
                onClick={() => void save()}
              >
                {saving ? "Saving…" : "Save shortcuts"}
              </Button>
              <Button
                variant="outline"
                disabled={!status?.supported || saving}
                onClick={() => setBindings(DEFAULTS)}
              >
                <Localized text={"Restore defaults"} />
              </Button>
            </div>
            {status?.registered && (
              <p className="text-xs text-muted-foreground">
                <Localized text={"Shortcuts are registered."} />
              </p>
            )}
            {status && !status.supported && (
              <p className="text-xs text-muted-foreground">
                <Localized
                  text={
                    "Monitor input switching currently requires a Windows controller."
                  }
                />
              </p>
            )}
            {(error || status?.error) && (
              <p role="alert" className="text-sm text-destructive">
                {error || status?.error}
              </p>
            )}
            {!isTauri() && (
              <p className="text-xs text-muted-foreground">
                <Localized
                  text={
                    "Shortcut registration requires the desktop application."
                  }
                />
              </p>
            )}
          </CardContent>
        </Card>
        <p className="flex items-start gap-2 text-xs leading-relaxed text-muted-foreground">
          <Keyboard className="mt-0.5 size-4 shrink-0" aria-hidden />
          <span>
            <Localized text="Switching moves the pointer to the next or previous assigned display. During input control, press" />{" "}
            <Kbd>Ctrl + Alt + Shift + F12</Kbd>{" "}
            <Localized text="to release input and end the session." />
          </span>
        </p>
      </div>
    </div>
  );
}
