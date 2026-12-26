import type { ReactNode } from "react";

interface PageHeaderProps {
  title: string;
  description?: string;
  actions?: ReactNode;
}

/**
 * Sticky page header used by every page: title, one-line description and
 * an optional actions slot on the right.
 */
export function PageHeader({ title, description, actions }: PageHeaderProps) {
  return (
    <header className="sticky top-0 z-10 flex items-start justify-between gap-4 border-b border-border/70 bg-background/85 px-6 py-4 backdrop-blur-md">
      <div className="min-w-0">
        <h1 className="truncate text-[15px] font-semibold tracking-tight">
          {title}
        </h1>
        {description ? (
          <p className="mt-0.5 truncate text-[13px] text-muted-foreground">
            {description}
          </p>
        ) : null}
      </div>
      {actions ? (
        <div className="flex shrink-0 items-center gap-2">{actions}</div>
      ) : null}
    </header>
  );
}
