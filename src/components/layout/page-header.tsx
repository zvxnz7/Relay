import type { ReactNode } from "react";
import { useLocale } from "@/hooks/use-locale";

interface PageHeaderProps {
  title: string;
  description?: string;
  actions?: ReactNode;
}

/**
 * Sticky title bar with an accessible description and
 * an optional actions slot on the right.
 */
export function PageHeader({ title, description, actions }: PageHeaderProps) {
  const { t } = useLocale();
  return (
    <header className="sticky top-0 z-10 flex min-h-[68px] flex-wrap items-center justify-between gap-3 border-b bg-background px-6 py-3">
      <h1 className="text-xl font-semibold tracking-tight">{t(title)}</h1>
      {description && <p className="sr-only">{t(description)}</p>}
      {actions && (
        <div className="flex flex-wrap items-center gap-2">{actions}</div>
      )}
    </header>
  );
}
