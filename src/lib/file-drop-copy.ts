import type { Locale } from "@/lib/localization";

// Kept with the file-drop workflow so its messages can be reviewed together.
const copy = {
  en: {
    title: "Choose a file destination",
    description: "These files will be sent only to the session you confirm.",
    destination: "Destination session",
    placeholder: "Select a session",
    files: "Files to send",
    send: "Confirm and send",
    unknown: "Unknown computer",
    identity: "Peer fingerprint",
    namesUnavailable:
      "Device names are unavailable. Verify the fingerprint and display before sending.",
    noSessions:
      "No file-enabled sessions remain. Cancel and reconnect to a host.",
    changed:
      "The selected session changed or disconnected. Choose the destination again.",
    unavailable: "The selected session no longer allows file transfers.",
    alreadyWaiting: "Another file selection is waiting for confirmation.",
    alreadySending:
      "A file selection is already being queued. Try again shortly.",
    invalid: "Select between 1 and 16 local files.",
    queued: "Files queued for transfer",
    dropZone: "Native file drop target",
    sessionLabel: "File session",
    pathLabel: "Local file path",
    pathPlaceholder: "Absolute file path",
    fileQueued: "File queued",
    dragDownloaded: "Drag downloaded",
    dragFile: "Drag file",
    unnamed: "Unnamed file",
  },
  pl: {
    title: "Wybierz miejsce docelowe plików",
    description: "Pliki zostaną wysłane tylko do sesji, którą potwierdzisz.",
    destination: "Sesja docelowa",
    placeholder: "Wybierz sesję",
    files: "Pliki do wysłania",
    send: "Potwierdź i wyślij",
    unknown: "Nieznany komputer",
    identity: "Odcisk klucza hosta",
    namesUnavailable:
      "Nazwy urządzeń są niedostępne. Przed wysłaniem sprawdź odcisk klucza i ekran.",
    noSessions:
      "Brak sesji z dostępem do plików. Anuluj i połącz się ponownie z hostem.",
    changed:
      "Wybrana sesja zmieniła się lub została rozłączona. Wybierz miejsce docelowe ponownie.",
    unavailable: "Wybrana sesja nie zezwala już na przesyłanie plików.",
    alreadyWaiting: "Inny wybór plików oczekuje na potwierdzenie.",
    alreadySending: "Trwa kolejkowanie plików. Spróbuj ponownie za chwilę.",
    invalid: "Wybierz od 1 do 16 lokalnych plików.",
    queued: "Pliki dodano do kolejki przesyłania",
    dropZone: "Obszar upuszczania plików",
    sessionLabel: "Sesja plików",
    pathLabel: "Ścieżka lokalnego pliku",
    pathPlaceholder: "Bezwzględna ścieżka pliku",
    fileQueued: "Plik dodano do kolejki",
    dragDownloaded: "Przeciągnij pobrany plik",
    dragFile: "Przeciągnij plik",
    unnamed: "Plik bez nazwy",
  },
} as const;

export function fileDropCopy(locale: Locale) {
  return copy[locale];
}

export type FileDropCopy = ReturnType<typeof fileDropCopy>;
