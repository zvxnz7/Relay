import { useCallback, useEffect, useState, type ReactNode } from "react";
import { LocaleContext } from "@/hooks/use-locale";
import { LOCALE_KEY, readLocale, type Locale } from "@/lib/localization";

export function LocaleProvider({ children }: { children: ReactNode }) {
  const [locale, updateLocale] = useState<Locale>(() => {
    try {
      return readLocale(window.localStorage);
    } catch {
      return "en";
    }
  });
  const setLocale = useCallback((next: Locale) => {
    // Surface storage failures to the caller before changing the displayed preference.
    window.localStorage.setItem(LOCALE_KEY, next);
    updateLocale(next);
  }, []);
  useEffect(() => {
    document.documentElement.lang = locale;
    const sync = (event: StorageEvent) => {
      if (event.key === LOCALE_KEY || event.key === null)
        try {
          updateLocale(readLocale(window.localStorage));
        } catch {
          updateLocale("en");
        }
    };
    window.addEventListener("storage", sync);
    return () => window.removeEventListener("storage", sync);
  }, [locale]);
  return (
    <LocaleContext.Provider value={{ locale, setLocale }}>
      {children}
    </LocaleContext.Provider>
  );
}
