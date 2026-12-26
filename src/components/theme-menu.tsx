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

/**
 * Compact appearance control for the sidebar footer.
 * Persists the choice via next-themes (localStorage) and applies it to
 * the document root immediately.
 */
export function ThemeMenu() {
  const { theme, setTheme } = useTheme();
  const activeLabel =
    THEME_OPTIONS.find((option) => option.value === theme)?.label ?? "Dark";

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost"
          size="sm"
          className="w-full justify-between px-2.5 text-muted-foreground hover:text-foreground"
        >
          <span className="flex items-center gap-2">
            <Sun className="size-3.5" aria-hidden />
            Appearance
          </span>
          <span className="text-[11px] text-muted-foreground/80">
            {activeLabel}
          </span>
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" side="top" className="w-40">
        <DropdownMenuLabel>Theme</DropdownMenuLabel>
        {THEME_OPTIONS.map((option) => (
          <DropdownMenuItem
            key={option.value}
            onClick={() => setTheme(option.value)}
          >
            <option.icon className="size-3.5" aria-hidden />
            {option.label}
            {theme === option.value ? (
              <Check className="ml-auto size-3.5 text-primary" aria-hidden />
            ) : null}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
