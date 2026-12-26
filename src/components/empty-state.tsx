import type { ReactNode } from "react";
import type { LucideIcon } from "lucide-react";

interface EmptyStateProps {
  icon: LucideIcon;
  title: string;
  description: string;
  action?: ReactNode;
}

/**
 * Polished empty state: muted icon tile, title, supporting copy and an
 * optional action. Used by every page that has no data to show yet.
 */
export function EmptyState({
  icon: Icon,
  title,
  description,
  action,
}: EmptyStateProps) {
  return (
    <div
      className="flex flex-1 items-center justify-center p-8"
      data-slot="empty-state"
    >
      <div className="flex max-w-sm flex-col items-center text-center">
        <div className="mb-4 flex size-12 items-center justify-center rounded-xl bg-muted text-muted-foreground ring-1 ring-border">
          <Icon className="size-5" aria-hidden />
        </div>
        <h2 className="text-sm font-semibold tracking-tight">{title}</h2>
        <p className="mt-1.5 text-[13px] leading-relaxed text-muted-foreground">
          {description}
        </p>
        {action ? <div className="mt-5">{action}</div> : null}
      </div>
    </div>
  );
}
