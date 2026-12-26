import {
  ArrowRightLeft,
  Keyboard,
  Maximize,
  Zap,
  type LucideIcon,
} from "lucide-react";
import { PageHeader } from "@/components/layout/page-header";
import { Card, CardContent } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Kbd } from "@/components/ui/kbd";

interface PlannedShortcut {
  name: string;
  description: string;
  icon: LucideIcon;
}

/** The planned default global shortcuts, shown as explicitly planned. */
const PLANNED_SHORTCUTS: PlannedShortcut[] = [
  {
    name: "Emergency: restore local input",
    description:
      "Immediately return keyboard and mouse control to this PC, no matter where the pointer currently is.",
    icon: Zap,
  },
  {
    name: "Switch to next device",
    description:
      "Move the active remote desktop to the next paired device in order.",
    icon: ArrowRightLeft,
  },
  {
    name: "Toggle remote desktop fullscreen",
    description:
      "Maximise or restore the active remote session within its assigned monitor.",
    icon: Maximize,
  },
];

/**
 * Shortcuts: the planned global shortcut set. Nothing is registered yet —
 * each entry is explicitly labelled as planned.
 */
export function ShortcutsPage() {
  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        title="Shortcuts"
        description="Global shortcuts for switching devices and reclaiming local input."
      />
      <div className="max-w-2xl space-y-3 p-6">
        <p className="text-[13px] leading-relaxed text-muted-foreground">
          Global shortcuts are registered once the input milestone lands. The
          default set below is planned, not yet active; every shortcut will be
          configurable here.
        </p>
        {PLANNED_SHORTCUTS.map((shortcut) => (
          <Card key={shortcut.name}>
            <CardContent className="flex items-center gap-3 py-3.5">
              <div className="flex size-9 shrink-0 items-center justify-center rounded-lg bg-muted text-muted-foreground ring-1 ring-border">
                <shortcut.icon className="size-4" aria-hidden />
              </div>
              <div className="min-w-0 flex-1">
                <p className="text-[13px] font-medium">{shortcut.name}</p>
                <p className="mt-0.5 text-xs leading-relaxed text-muted-foreground">
                  {shortcut.description}
                </p>
              </div>
              <div className="flex shrink-0 flex-col items-end gap-1.5">
                <Kbd>Unassigned</Kbd>
                <Badge variant="outline" className="text-[10px]">
                  Planned
                </Badge>
              </div>
            </CardContent>
          </Card>
        ))}
        <p className="flex items-center gap-1.5 text-xs text-muted-foreground/80">
          <Keyboard className="size-3.5" aria-hidden />
          Shortcuts will be configurable on this page, including the emergency
          local-input restore.
        </p>
      </div>
    </div>
  );
}
