import { RadioGroup } from "radix-ui";
import { useTheme } from "next-themes";
import { cn } from "cn";
import { THEME_OPTIONS } from "@/lib/theme";
import { useLocale } from "@/hooks/use-locale";

/**
 * Segmented theme control used on the Settings page.
 * Mirrors {@link ThemeMenu} but as an always-visible radiogroup.
 */
export function ThemePicker() {
  const { theme, setTheme } = useTheme();
  const { t } = useLocale();

  return (
    <RadioGroup.Root
      value={theme}
      onValueChange={setTheme}
      orientation="horizontal"
      aria-label={t("Theme")}
      className="inline-flex items-center gap-0.5 rounded-lg bg-muted p-0.5"
    >
      {THEME_OPTIONS.map((option) => {
        const active = theme === option.value;
        return (
          <RadioGroup.Item
            key={option.value}
            value={option.value}
            className={cn(
              "flex items-center gap-1.5 rounded-md px-2.5 py-1 text-xs font-medium transition-all duration-150 focus-visible:outline-2 focus-visible:outline-ring",
              active
                ? "bg-card text-foreground shadow-sm ring-1 ring-border"
                : "text-muted-foreground hover:text-foreground",
            )}
          >
            <option.icon className="size-3.5" aria-hidden />
            {t(option.label)}
          </RadioGroup.Item>
        );
      })}
    </RadioGroup.Root>
  );
}
