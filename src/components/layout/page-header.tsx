import type { ReactNode } from "react";
import { useLocale } from "@/hooks/use-locale";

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
  const { t } = useLocale();
  return (
    <header className="sticky top-0 z-10 flex items-start justify-between gap-4 border-b border-border/70 bg-background/85 px-6 py-4 backdrop-blur-md">
      <div className="min-w-0">
        <h1 className="text-[15px] font-semibold tracking-tight">{t(title)}</h1>
        {description ? (
          <p className="mt-0.5 text-[13px] text-muted-foreground">
            {t(description)}
          </p>
        ) : null}
      </div>
      {actions ? (
        <div className="flex shrink-0 items-center gap-2">{actions}</div>
      ) : null}
    </header>
  );
}
