import { AppWindow, Monitor } from "lucide-react";
import type { useViewerMode } from "@/hooks/use-viewer-mode";
import { Button } from "@/components/ui/button";
import { useLocale } from "@/hooks/use-locale";

export function ViewerMode({
  mode,
  compact = false,
}: {
  compact?: boolean;
  mode: ReturnType<typeof useViewerMode>;
}) {
  const { t } = useLocale();
  return (
    <div className="space-y-2">
      <div
        role="group"
        aria-label={t("Viewer mode")}
        className="inline-flex gap-1 rounded-lg bg-muted p-1"
      >
        {[true, false].map((value) => {
          const Icon = value ? AppWindow : Monitor;
          return (
            <Button
              key={String(value)}
              type="button"
              size="sm"
              variant={value === mode.windowed ? "secondary" : "ghost"}
              className={
                value === mode.windowed ? "bg-background shadow-sm" : ""
              }
              aria-pressed={value === mode.windowed}
              onClick={() => mode.choose(value)}
            >
              <Icon aria-hidden />
              {t(value ? "Window" : "Full monitor")}
            </Button>
          );
        })}
      </div>
      <p className={compact ? "sr-only" : "text-xs text-muted-foreground"}>
        {t(
          mode.windowed
            ? "Move or resize the viewer. Click inside to focus it."
            : "Use the entire display. Move across its edge to switch control.",
        )}
      </p>
    </div>
  );
}
