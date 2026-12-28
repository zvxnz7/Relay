import { Localized } from "@/components/localized";
import { Monitor } from "lucide-react";
import type { MonitorOption } from "@/hooks/use-session";
import { adjacentDisplay, displayBounds } from "@/lib/display-layout";

export function DisplayLayout({
  displays,
  selected,
  onSelect,
  assigned = [],
  disabled = [],
}: {
  displays: MonitorOption[];
  selected: string;
  onSelect: (id: string) => void;
  assigned?: string[];
  disabled?: string[];
}) {
  const bounds = displayBounds(displays);
  if (!bounds)
    return (
      <p className="text-sm text-muted-foreground">
        <Localized text={"No displays detected."} />
      </p>
    );
  return (
    <div className="flex min-h-44 items-center justify-center rounded-lg border bg-muted/40 p-4">
      <div
        className="relative"
        style={{
          width: `min(100%, ${(bounds.width / bounds.height) * 260}px)`,
          aspectRatio: `${bounds.width} / ${bounds.height}`,
        }}
      >
        {displays.map((display, index) => (
          <button
            type="button"
            key={display.id}
            aria-label={`Display ${index + 1} ${display.label}`}
            aria-pressed={selected === display.id}
            disabled={disabled.includes(display.id)}
            title={
              display.label + " · " + display.width + " × " + display.height
            }
            onKeyDown={(event) => {
              const next = adjacentDisplay(
                displays,
                display,
                event.key,
                disabled,
              );
              if (!next) return;
              event.preventDefault();
              onSelect(next.id);
              const buttons =
                event.currentTarget.parentElement?.querySelectorAll("button");
              buttons?.[displays.indexOf(next)]?.focus();
            }}
            onClick={() => onSelect(display.id)}
            className={`absolute flex flex-col items-center justify-center overflow-hidden rounded-md border-2 text-sm transition-colors focus-visible:outline-2 focus-visible:outline-ring disabled:cursor-not-allowed disabled:opacity-60 ${
              selected === display.id
                ? "border-primary bg-primary/15 text-primary"
                : "border-border bg-card text-foreground hover:border-primary"
            }`}
            style={{
              left: `${((display.x - bounds.left) / bounds.width) * 100}%`,
              top: `${((display.y - bounds.top) / bounds.height) * 100}%`,
              width: `${(display.width / bounds.width) * 100}%`,
              height: `${(display.height / bounds.height) * 100}%`,
              transform: "scale(.96)",
            }}
          >
            <Monitor className="size-4" aria-hidden />
            <span className="font-semibold">{index + 1}</span>
            <span className="text-[11px] tabular-nums">
              {display.width} × {display.height}
            </span>
            {assigned.includes(display.id) && (
              <span className="text-[10px]">
                <Localized text={"Assigned"} />
              </span>
            )}
          </button>
        ))}
      </div>
    </div>
  );
}
