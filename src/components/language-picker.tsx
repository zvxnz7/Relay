import { useState } from "react";
import { RadioGroup } from "radix-ui";
import { useLocale } from "@/hooks/use-locale";
import { errorMessage } from "@/lib/tauri";

export function LanguagePicker() {
  const { locale, setLocale, t } = useLocale();
  const [failure, setFailure] = useState("");
  return (
    <div className="space-y-2">
      <RadioGroup.Root
        aria-label={t("Language")}
        value={locale}
        onValueChange={(value) => {
          if (value !== "en" && value !== "pl") return;
          try {
            setLocale(value);
            setFailure("");
          } catch (error) {
            setFailure(errorMessage(error));
          }
        }}
        className="flex flex-wrap gap-2"
      >
        {(
          [
            ["en", "English"],
            ["pl", "Polish"],
          ] as const
        ).map(([value, label]) => (
          <RadioGroup.Item
            key={value}
            value={value}
            className="rounded-md border px-3 py-1.5 text-sm focus-visible:outline-2 focus-visible:outline-ring data-[state=checked]:border-primary data-[state=checked]:bg-muted"
          >
            {t(label)}
          </RadioGroup.Item>
        ))}
      </RadioGroup.Root>
      {failure && (
        <p role="alert" className="text-sm text-destructive">
          {failure}
        </p>
      )}
    </div>
  );
}
