import { useLocale } from "@/hooks/use-locale";

/** Translate application-owned text. Never pass device names or user content. */
export function Localized({ text }: { text: string }) {
  const { t } = useLocale();
  return <>{t(text)}</>;
}
