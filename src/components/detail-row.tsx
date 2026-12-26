import type { ReactNode } from "react";

/** A label/value row used inside info cards (Overview, Settings, …). */
export function DetailRow({
  label,
  children,
}: {
  label: string;
  children: ReactNode;
}) {
  return (
    <div className="flex items-center justify-between gap-4 py-1.5 text-[13px]">
      <span className="shrink-0 text-muted-foreground">{label}</span>
      <span className="truncate font-medium">{children}</span>
    </div>
  );
}
