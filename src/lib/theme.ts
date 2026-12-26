import { Contrast, Moon, Sun, type LucideIcon } from "lucide-react";

/** Theme modes offered by Relay, in display order. */
export const THEME_OPTIONS = [
  { value: "light", label: "Light", icon: Sun },
  { value: "dark", label: "Dark", icon: Moon },
  { value: "system", label: "System", icon: Contrast },
] as const satisfies ReadonlyArray<{
  value: "light" | "dark" | "system";
  label: string;
  icon: LucideIcon;
}>;
