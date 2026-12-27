import type { ReactNode } from "react";
import { useLocale } from "@/hooks/use-locale";

/** A label/value row used inside info cards (Overview, Settings, …). */
export function DetailRow({
  label,
  children,
}: {
  label: string;
  children: ReactNode;
}) {
  const { t } = useLocale();
  return (
    <div className="flex items-center justify-between gap-4 py-1.5 text-[13px]">
      <span className="shrink-0 text-muted-foreground">{t(label)}</span>
      <span className="truncate font-medium">{children}</span>
    </div>
  );
}
