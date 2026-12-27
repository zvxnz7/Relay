import { Check, Sun } from "lucide-react";
import { useTheme } from "next-themes";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { THEME_OPTIONS } from "@/lib/theme";
import { useLocale } from "@/hooks/use-locale";

/**
 * Compact appearance control for the sidebar footer.
 * Persists the choice via next-themes (localStorage) and applies it to
 * the document root immediately.
 */
export function ThemeMenu() {
  const { theme, setTheme } = useTheme();
  const { t } = useLocale();
  const activeLabel =
    THEME_OPTIONS.find((option) => option.value === theme)?.label ?? "Dark";

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost"
          size="sm"
          aria-label={t("Appearance")}
          className="w-full justify-between px-2.5 text-muted-foreground hover:text-foreground max-[760px]:justify-center max-[760px]:px-0"
        >
          <span className="flex items-center gap-2">
            <Sun className="size-3.5" aria-hidden />
            <span className="max-[760px]:sr-only">{t("Appearance")}</span>
          </span>
          <span className="text-[11px] text-muted-foreground/80 max-[760px]:hidden">
            {t(activeLabel)}
          </span>
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" side="top" className="w-40">
        <DropdownMenuLabel>{t("Theme")}</DropdownMenuLabel>
        {THEME_OPTIONS.map((option) => (
          <DropdownMenuItem
            key={option.value}
            onClick={() => setTheme(option.value)}
          >
            <option.icon className="size-3.5" aria-hidden />
            {t(option.label)}
            {theme === option.value ? (
              <Check className="ml-auto size-3.5 text-primary" aria-hidden />
            ) : null}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
