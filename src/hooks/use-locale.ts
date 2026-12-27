import { createContext, useContext, useCallback } from "react";
import type { Locale } from "@/lib/localization";
import { translate } from "@/lib/localization";

export const LocaleContext = createContext<{
  locale: Locale;
  setLocale: (locale: Locale) => void;
}>({
  locale: "en",
  setLocale: () => {
    throw new Error("Locale provider is missing");
  },
});

export function useLocale() {
  const { locale, setLocale } = useContext(LocaleContext);
  const t = useCallback((text: string) => translate(locale, text), [locale]);
  return { locale, setLocale, t };
}
