import { useLocale } from "@/hooks/use-locale";
import { KEYBOARD_MAPPINGS } from "@/lib/keyboard";
import type { KeyboardMapping } from "@/lib/keyboard";

export function KeyboardOptions({
  value,
  onChange,
}: {
  value: KeyboardMapping;
  onChange: (value: KeyboardMapping) => void;
}) {
  const { t } = useLocale();
  return (
    <label className="block space-y-1">
      <span>{t("Keyboard letter mapping")}</span>
      <select
        className="h-9 w-full rounded-md border bg-background px-3 text-sm"
        value={value}
        onChange={(event) => {
          const option = KEYBOARD_MAPPINGS.find(
            ([mapping]) => mapping === event.target.value,
          );
          if (option) onChange(option[0]);
        }}
      >
        {KEYBOARD_MAPPINGS.map(([mapping, label]) => (
          <option key={mapping} value={mapping}>
            {t(label)}
          </option>
        ))}
      </select>
      <span className="block text-xs text-muted-foreground">
        {t(
          "Map letter positions from the local layout to the host layout. Symbols and number keys follow the host layout.",
        )}
      </span>
    </label>
  );
}
