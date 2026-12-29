import { ChevronDown, type LucideIcon } from "lucide-react";
import { useId, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";

export function ConnectionOptions({
  title,
  icon: Icon,
  hint,
  children,
  defaultOpen = false,
  unmountOnClose = false,
}: {
  title: string;
  icon: LucideIcon;
  hint?: string;
  children: ReactNode;
  defaultOpen?: boolean;
  unmountOnClose?: boolean;
}) {
  const panel = useId();
  const [open, setOpen] = useState(defaultOpen);
  return (
    <div className="min-w-0 border-t pt-1.5">
      <Button
        type="button"
        variant="ghost"
        className="h-auto min-h-9 w-full flex-wrap justify-start gap-2 px-1 text-[13px]"
        aria-expanded={open}
        aria-controls={panel}
        aria-label={title}
        aria-describedby={hint ? panel + "-hint" : undefined}
        onClick={() => setOpen(!open)}
      >
        <Icon className="text-muted-foreground" aria-hidden />
        <span className="truncate">{title}</span>
        {hint && (
          <span
            id={panel + "-hint"}
            className="ml-auto min-w-0 flex-1 text-right text-xs break-all whitespace-normal font-normal text-muted-foreground"
          >
            {hint}
          </span>
        )}
        <ChevronDown
          aria-hidden
          className={`${hint ? "" : "ml-auto"} text-muted-foreground transition-transform motion-reduce:transition-none ${open ? "rotate-180" : ""}`}
        />
      </Button>
      <div
        id={panel}
        hidden={!open}
        className="space-y-3 px-1 pt-2 pb-3 text-sm"
      >
        {(open || !unmountOnClose) && children}
      </div>
    </div>
  );
}
