import { remoteDesktopPolish } from "@/lib/remote-desktop-pl";
import { interfacePolish } from "@/lib/interface-pl";

/** Relay's supported interface languages. Untranslated text falls back to English. */
export type Locale = "en" | "pl";
export const LOCALE_KEY = "relay.locale.v1";

const polish: Record<string, string> = {
  ...remoteDesktopPolish,
  ...interfacePolish,
  "An unexpected error occurred. Try again or open Settings to create a diagnostic report.":
    "Wystąpił nieoczekiwany błąd. Spróbuj ponownie lub utwórz raport diagnostyczny w Ustawieniach.",
  "Primary navigation": "Nawigacja główna",
  "Manage paired computers, shortcuts and host permissions in":
    "Zarządzaj sparowanymi komputerami, skrótami i uprawnieniami hosta w sekcjach",
  and: "oraz",
  "Settings file exceeds 4 KiB.": "Plik ustawień przekracza 4 KiB.",
  "Invalid settings JSON.": "Nieprawidłowy format JSON ustawień.",
  "Invalid settings document.": "Nieprawidłowy dokument ustawień.",
  "Unsupported settings version or fields.":
    "Nieobsługiwana wersja lub pola ustawień.",
  "Invalid theme or language.": "Nieprawidłowy motyw lub język.",
  "Clipboard unavailable. Select and copy the report below.":
    "Schowek jest niedostępny. Zaznacz i skopiuj raport poniżej.",
  Workspace: "Obszar roboczy",
  Transfer: "Przesyłanie",
  System: "System",
  Overview: "Przegląd",
  Devices: "Urządzenia",
  "Remote Desktop": "Pulpit zdalny",
  Displays: "Ekrany",
  Files: "Pliki",
  Clipboard: "Schowek",
  "System Monitor": "Monitor systemu",
  Administration: "Administracja",
  Shortcuts: "Skróty",
  Settings: "Ustawienia",
  Appearance: "Wygląd",
  Theme: "Motyw",
  Light: "Jasny",
  Dark: "Ciemny",
  Language: "Język",
  English: "Angielski",
  Polish: "Polski",
  "Choose the language used by Relay.": "Wybierz język interfejsu Relay.",
  "Connecting…": "Łączenie…",
  "Sharing desktop": "Udostępnianie pulpitu",
  "Viewing desktop": "Wyświetlanie pulpitu",
  "Session unavailable": "Sesja niedostępna",
  "Local only": "Tylko lokalnie",
  "End all sessions": "Zakończ wszystkie sesje",
  "Start a paired session in Remote Desktop.":
    "Uruchom sparowaną sesję w sekcji Pulpit zdalny.",
  "Status of Relay and the machine it runs on.":
    "Stan Relay i komputera, na którym działa.",
  "This machine": "Ten komputer",
  "The computer Relay runs on.": "Komputer, na którym działa Relay.",
  Hostname: "Nazwa hosta",
  "Operating system": "System operacyjny",
  Architecture: "Architektura",
  "Relay version": "Wersja Relay",
  "Computers paired with Relay.": "Komputery sparowane z Relay.",
  "Saved trust": "Zapisane zaufanie",
  "Manage discovery and trusted computers in Devices.":
    "Zarządzaj wykrywaniem i zaufanymi komputerami w sekcji Urządzenia.",
  Sessions: "Sesje",
  "Active remote desktop sessions.": "Aktywne sesje pulpitu zdalnego.",
  active: "aktywne",
  "Open Remote Desktop to connect or share this computer.":
    "Otwórz Pulpit zdalny, aby połączyć się lub udostępnić ten komputer.",
  "Getting connected": "Pierwsze połączenie",
  "Connect two computers you trust in three steps.":
    "Połącz dwa zaufane komputery w trzech krokach.",
  "Start the host": "Uruchom hosta",
  "On the other computer, open Devices and start hosting.":
    "Na drugim komputerze otwórz Urządzenia i uruchom hosta.",
  "Pair both computers": "Sparuj komputery",
  "Add the host address and compare the code on both screens before approving.":
    "Dodaj adres hosta i porównaj kod na obu ekranach przed zatwierdzeniem.",
  "Share a desktop": "Udostępnij pulpit",
  "Choose the display and permissions on each computer, then start the session.":
    "Wybierz ekran i uprawnienia na każdym komputerze, a następnie rozpocznij sesję.",
  "Open Devices": "Otwórz urządzenia",
  "Review devices": "Sprawdź urządzenia",
  "Open Remote Desktop": "Otwórz pulpit zdalny",
  "Discover computers and manage trusted connections.":
    "Wykrywaj komputery i zarządzaj zaufanymi połączeniami.",
  Computers: "Komputery",
  "Nearby devices appear automatically. Add an IP address for a VPN or another network.":
    "Urządzenia w pobliżu pojawiają się automatycznie. Dodaj adres IP dla VPN lub innej sieci.",
  "Pair with an invitation": "Sparuj za pomocą zaproszenia",
  "Paste an invitation created on the host. The host can create it ahead of time. Nearby computers are found automatically.":
    "Wklej zaproszenie utworzone na hoście. Można je utworzyć wcześniej. Komputery w pobliżu są wykrywane automatycznie.",
  "Paste an invitation created on the host. Invitations expire after 24 hours. Pairing stays saved until you forget or revoke the device.":
    "Wklej zaproszenie utworzone na hoście. Zaproszenia wygasają po 24 godzinach. Parowanie pozostaje zapisane do czasu usunięcia urządzenia lub cofnięcia dostępu.",
  "Pairing invitation": "Zaproszenie do parowania",
  "Pair using a device ID": "Sparuj za pomocą identyfikatora urządzenia",
  "Host device ID": "Identyfikator urządzenia hosta",
  "Pair by device ID": "Sparuj przez identyfikator",
  "Start the pairing service on the host. Compare and approve the matching code once on both computers.":
    "Uruchom usługę parowania na hoście. Porównaj i zatwierdź zgodny kod raz na obu komputerach.",
  "Pairing started. Confirm matching codes on both computers.":
    "Rozpoczęto parowanie. Potwierdź zgodność kodów na obu komputerach.",
  "Optional host IP and port": "Opcjonalny adres IP i port hosta",
  "Host IP:port if not discovered": "IP i port hosta, jeśli nie został wykryty",
  "Pair computer": "Sparuj komputer",
  "Automatic discovery is unavailable. Add the device by IP.":
    "Automatyczne wykrywanie jest niedostępne. Dodaj urządzenie przez IP.",
  "Device IP and port": "Adres IP i port urządzenia",
  Add: "Dodaj",
  "Adding…": "Dodawanie…",
  "Add an internet device": "Dodaj urządzenie internetowe",
  "Self-hosted relay URL": "Adres własnego serwera przekaźnikowego",
  "Relay access token (if required)":
    "Token dostępu do przekaźnika (opcjonalny)",
  "Host pairing ticket": "Identyfikator parowania hosta",
  "Saved connections": "Zapisane połączenia",
  "Reconnect with the permissions you selected earlier. Remembered sharing starts when Relay runs on this computer.":
    "Połącz się ponownie z wcześniej wybranymi uprawnieniami. Zapamiętane udostępnianie uruchamia się wraz z Relay na tym komputerze.",
  "Remembered sharing": "Zapamiętane udostępnianie",
  "Previous connection": "Poprzednie połączenie",
  Reconnect: "Połącz ponownie",
  "Revoke access": "Cofnij dostęp",
  Forget: "Zapomnij",
  "Application preferences and information.":
    "Preferencje i informacje o aplikacji.",
  "Choose how Relay looks on this machine.":
    "Wybierz wygląd Relay na tym komputerze.",
  "The system option follows your operating system colour scheme. Your choice is stored locally on this machine.":
    "Opcja systemowa dopasowuje kolory do systemu operacyjnego. Wybór jest zapisywany lokalnie.",
  About: "Informacje",
  "Relay and the machine it runs on.": "Relay i komputer, na którym działa.",
  Application: "Aplikacja",
  Version: "Wersja",
  Platform: "Platforma",
  "Local compatibility": "Zgodność lokalna",
  "Check display layout and transfer limits without capturing your screen or reading your clipboard.":
    "Sprawdź układ ekranów i limity przesyłania bez przechwytywania ekranu ani odczytywania schowka.",
  "Check this computer": "Sprawdź ten komputer",
  "Checking…": "Sprawdzanie…",
  "Displays with valid geometry": "Ekrany z prawidłową geometrią",
  "Maximum file chunk": "Maksymalny rozmiar fragmentu pliku",
  "Clipboard payload limit": "Limit danych schowka",
  Cancel: "Anuluj",
  Save: "Zapisz",
  Apply: "Zastosuj",
  Close: "Zamknij",
  Open: "Otwórz",
  Remove: "Usuń",
  Delete: "Usuń",
  Edit: "Edytuj",
  Refresh: "Odśwież",
  Retry: "Ponów",
  "Viewer mode": "Tryb widoku",
  Window: "Okno",
  "Full monitor": "Cały monitor",
  "Move or resize the viewer. Click inside to focus it.":
    "Przesuń okno lub zmień jego rozmiar. Kliknij wewnątrz, aby je aktywować.",
  "Use the entire display. Move across its edge to switch control.":
    "Użyj całego ekranu. Przesuń wskaźnik poza krawędź, aby przełączyć sterowanie.",
  "Quick connect": "Szybkie połączenie",
  Connect: "Połącz",
  "Add a computer": "Dodaj komputer",
  "Hide setup": "Ukryj konfigurację",
  Disconnect: "Rozłącz",
  Start: "Uruchom",
  Stop: "Zatrzymaj",
  Restart: "Uruchom ponownie",
  Confirm: "Potwierdź",
  Continue: "Kontynuuj",
  Back: "Wstecz",
  "Loading…": "Ładowanie…",
  "Loading page…": "Ładowanie strony…",
  "Loading update settings…": "Ładowanie ustawień aktualizacji…",
  "Check for updates": "Sprawdź aktualizacje",
  "Install and restart": "Zainstaluj i uruchom ponownie",
  "Application updates": "Aktualizacje aplikacji",
  "Automatic updates": "Automatyczne aktualizacje",
  "Check periodically and verify new releases in the background.":
    "Sprawdzaj okresowo i weryfikuj nowe wydania w tle.",
  "Relay is up to date.": "Relay jest aktualny.",
  "No update check has completed yet.":
    "Nie ukończono jeszcze sprawdzania aktualizacji.",
  "Import and export": "Import i eksport",
  "Transfer appearance and language preferences between installations.":
    "Przenoś ustawienia wyglądu i języka między instalacjami.",
  "Export settings": "Eksportuj ustawienia",
  "Import settings": "Importuj ustawienia",
  "Settings JSON": "Ustawienia JSON",
  "Paste settings JSON": "Wklej ustawienia JSON",
  "Review import": "Sprawdź import",
  "Apply imported settings": "Zastosuj importowane ustawienia",
  "Settings imported.": "Zaimportowano ustawienia.",
  Diagnostics: "Diagnostyka",
  "Create a local report without device identities, addresses, file names or clipboard contents.":
    "Utwórz lokalny raport bez identyfikatorów urządzeń, adresów, nazw plików i zawartości schowka.",
  "Create diagnostic report": "Utwórz raport diagnostyczny",
  "Diagnostic report": "Raport diagnostyczny",
  "Copy report": "Kopiuj raport",
  "Report copied.": "Skopiowano raport.",
  "No data is sent automatically. Review the report before sharing.":
    "Żadne dane nie są wysyłane automatycznie. Sprawdź raport przed udostępnieniem.",
  "Skip to main content": "Przejdź do treści głównej",
  "Remote desktop sessions": "Sesje pulpitu zdalnego",
  "Remote hosts": "Hosty zdalne",
  "System metrics": "Metryki systemu",
  "Process list": "Lista procesów",
  "Power actions": "Operacje zasilania",
  "Shell access": "Dostęp do powłoki",
  "Server administration": "Administracja serwerem",
  "File transfer": "Przesyłanie plików",
  "Shared folders": "Udostępnione foldery",
  "Device groups": "Grupy urządzeń",
  Monitoring: "Monitorowanie",
  Terminal: "Terminal",
  "Open terminal": "Otwórz terminal",
  "Screen sharing": "Udostępnianie ekranu",
  Connection: "Połączenie",
  Permissions: "Uprawnienia",
  Audio: "Dźwięk",
  Video: "Wideo",
  Keyboard: "Klawiatura",
  Mouse: "Mysz",
  Power: "Zasilanie",
  Connected: "Połączono",
  Disconnected: "Rozłączono",
  Local: "Lokalny",
  Remote: "Zdalny",
  Name: "Nazwa",
  Status: "Stan",
  Address: "Adres",
  Options: "Opcje",
  Enabled: "Włączone",
  Disabled: "Wyłączone",
  Unavailable: "Niedostępne",
  "No devices found.": "Nie znaleziono urządzeń.",
  "No active sessions.": "Brak aktywnych sesji.",
  Pages: "Strony",
  "On the other computer, open Devices and create a pairing invitation.":
    "Na drugim komputerze otw\u00f3rz Urz\u0105dzenia i utw\u00f3rz zaproszenie do parowania.",
  "Paste the invitation in Devices. Once paired, Relay remembers the trusted computer.":
    "Wklej zaproszenie w sekcji Urz\u0105dzenia. Po sparowaniu Relay zapami\u0119ta zaufany komputer.",
  "Choose the display and permissions, then enable remembered access for one-click reconnection.":
    "Wybierz ekran i uprawnienia, a nast\u0119pnie w\u0142\u0105cz zapami\u0119tany dost\u0119p, aby \u0142\u0105czy\u0107 si\u0119 jednym klikni\u0119ciem.",
  "Only theme and language are included. Pairings, credentials, permissions and connection settings stay on this computer.":
    "Eksport obejmuje tylko motyw i j\u0119zyk. Pary, dane uwierzytelniaj\u0105ce, uprawnienia i ustawienia po\u0142\u0105cze\u0144 pozostaj\u0105 na tym komputerze.",
  "Or choose a JSON file": "Lub wybierz plik JSON",
  Action: "Dzia\u0142anie",
  "Add group": "Dodaj grup\u0119",
  "Add internet device": "Dodaj urz\u0105dzenie internetowe",
  "Add shortcut": "Dodaj skr\u00f3t",
  "After a delay": "Po op\u00f3\u017anieniu",
  "All devices": "Wszystkie urz\u0105dzenia",
  "Application information is unavailable.":
    "Informacje o aplikacji s\u0105 niedost\u0119pne.",
  Assigned: "Przypisane",
  "Audio quality": "Jako\u015b\u0107 d\u017awi\u0119ku",

  "Back to Overview": "Wr\u00f3\u0107 do przegl\u0105du",
  "Browse folders the host has explicitly shared. Downloads go to Relay Inbox.":
    "Przegl\u0105daj foldery udost\u0119pnione przez hosta. Pliki trafiaj\u0105 do skrzynki Relay.",
  "CPU usage": "U\u017cycie CPU",
  "Cancel host recovery": "Anuluj odzyskiwanie hosta",
  "Check power support": "Sprawd\u017a obs\u0142ug\u0119 zasilania",
  "Choose a paired host above. The host must grant each operation locally. Shell access runs as the host account.":
    "Wybierz sparowanego hosta. Host musi lokalnie zezwoli\u0107 na ka\u017cd\u0105 operacj\u0119. Pow\u0142oka dzia\u0142a na koncie hosta.",
  "Choose a paired host. Its local account must grant each operation.":
    "Wybierz sparowanego hosta. Jego lokalne konto musi zezwoli\u0107 na ka\u017cd\u0105 operacj\u0119.",
  "Choose when Relay starts and whether hosting continues after closing the window.":
    "Wybierz, kiedy Relay si\u0119 uruchamia i czy host dzia\u0142a po zamkni\u0119ciu okna.",
  "Close logs": "Zamknij dzienniki",
  "Closing the window keeps the host available. Quit from the tray to stop hosting.":
    "Zamkni\u0119cie okna pozostawia hosta dost\u0119pnego. Zako\u0144cz aplikacj\u0119 z zasobnika, aby zatrzyma\u0107 hosta.",
  "Codes match": "Kody s\u0105 zgodne",
  "Codes match \u00b7 Approve": "Kody s\u0105 zgodne \u00b7 Zatwierd\u017a",
  "Command Prompt": "Wiersz polecenia",
  "Compare this code on the controller.":
    "Por\u00f3wnaj ten kod na kontrolerze.",
  "Compare this code with the host before confirming.":
    "Przed zatwierdzeniem por\u00f3wnaj kod z hostem.",
  "Confirm forget": "Potwierd\u017a zapomnienie",
  "Confirm reset": "Potwierd\u017a reset",
  "Confirm revoke": "Potwierd\u017a cofni\u0119cie",
  "Confirm sleep": "Potwierd\u017a u\u015bpienie",
  "Confirm termination": "Potwierd\u017a zako\u0144czenie",
  "Connect a desktop with file exchange enabled to browse its libraries.":
    "Po\u0142\u0105cz si\u0119 z pulpitem z w\u0142\u0105czon\u0105 wymian\u0105 plik\u00f3w, aby przegl\u0105da\u0107 biblioteki.",
  "Container terminal": "Terminal kontenera",
  "Create an invitation to pair later. Start screen sharing in Remote Desktop.":
    "Utw\u00f3rz zaproszenie, aby sparowa\u0107 p\u00f3\u017aniej. Udost\u0119pnianie ekranu uruchom w sekcji Pulpit zdalny.",
  "Default shell": "Domy\u015blna pow\u0142oka",
  Deny: "Odrzu\u0107",
  "Device dashboards": "Panele urz\u0105dze\u0144",
  "Device list unavailable \u00b7":
    "Lista urz\u0105dze\u0144 niedost\u0119pna \u00b7",
  "Discovery unavailable. Connect by IP.":
    "Wykrywanie niedost\u0119pne. Po\u0142\u0105cz si\u0119 przez IP.",
  "Display arrangement": "Uk\u0142ad ekran\u00f3w",
  Download: "Pobierz",
  "Download signed releases automatically and install them when you are ready.":
    "Pobieraj podpisane wydania automatycznie i instaluj je w dogodnym momencie.",
  "Drop up to 16 local files here or enter an absolute path.":
    "Upu\u015b\u0107 do 16 lokalnych plik\u00f3w lub wpisz pe\u0142n\u0105 \u015bcie\u017ck\u0119.",
  Expires: "Wygasa",
  "GPU telemetry is unavailable on this host.":
    "Telemetria GPU jest niedost\u0119pna na tym ho\u015bcie.",
  "Grant individual capabilities to a paired controller. Shell access runs with this account's privileges.":
    "Przyznaj sparowanemu kontrolerowi poszczeg\u00f3lne uprawnienia. Pow\u0142oka dzia\u0142a z uprawnieniami tego konta.",
  "Grant paired desktop sessions read-only access to selected folders. Removing a library revokes access.":
    "Zezw\u00f3l sparowanym sesjom na odczyt wybranych folder\u00f3w. Usuni\u0119cie biblioteki cofa dost\u0119p.",
  "Hide the window when Relay launches at login.":
    "Ukryj okno podczas uruchamiania Relay przy logowaniu.",
  "High quality": "Wysoka jako\u015b\u0107",
  "Host recovery failed and will retry.":
    "Odzyskiwanie hosta nie powiod\u0142o si\u0119. Nast\u0105pi ponowna pr\u00f3ba.",
  "Host this computer": "Udost\u0119pnij ten komputer",
  Immediately: "Natychmiast",
  "Inventories require server read access. Changes require server control access. Container terminals also require shell access.":
    "Odczyt wymaga dost\u0119pu do inwentarza serwera. Zmiany wymagaj\u0105 sterowania serwerem. Terminal kontenera wymaga te\u017c dost\u0119pu do pow\u0142oki.",
  "Keep running in the tray": "Dzia\u0142aj w zasobniku",
  "Launch at login": "Uruchamiaj przy logowaniu",
  Libraries: "Biblioteki",
  "Listing and termination require separate permissions on the host.":
    "Wy\u015bwietlanie i ko\u0144czenie proces\u00f3w wymagaj\u0105 oddzielnych uprawnie\u0144 na ho\u015bcie.",
  "Load resources": "Wczytaj zasoby",
  "Loading folder\u2026": "Wczytywanie folderu\u2026",
  "Loading host status\u2026": "Wczytywanie stanu hosta\u2026",
  "Loading startup settings\u2026":
    "Wczytywanie ustawie\u0144 uruchamiania\u2026",
  "Loading terminal\u2026": "Wczytywanie terminala\u2026",
  Logs: "Dzienniki",
  "Looking for devices\u2026": "Wyszukiwanie urz\u0105dze\u0144\u2026",
  "Low bandwidth": "Ma\u0142a przepustowo\u015b\u0107",
  "Machine information is unavailable.":
    "Informacje o komputerze s\u0105 niedost\u0119pne.",
  Memory: "Pami\u0119\u0107",
  "Memory usage": "U\u017cycie pami\u0119ci",
  "Monitor and alert while Relay is open":
    "Monitoruj i zg\u0142aszaj alerty, gdy Relay jest otwarty",
  "Monitor input switching currently requires a Windows controller.":
    "Prze\u0142\u0105czanie wej\u015bcia mi\u0119dzy ekranami wymaga obecnie kontrolera Windows.",
  "Monitor switching": "Prze\u0142\u0105czanie ekran\u00f3w",
  "Mute playback": "Wycisz odtwarzanie",
  Next: "Nast\u0119pny",
  "No alerts recorded.": "Brak zapisanych alert\u00f3w.",
  "No computers found": "Nie znaleziono komputer\u00f3w.",
  "No containers found.": "Nie znaleziono kontener\u00f3w.",
  "No displays detected.": "Nie wykryto ekran\u00f3w.",
  "No folders are shared.": "Brak udost\u0119pnionych folder\u00f3w.",
  "No host shortcuts configured.":
    "Nie skonfigurowano skr\u00f3t\u00f3w hosta.",
  "No paired devices in this view.":
    "W tym widoku nie ma sparowanych urz\u0105dze\u0144.",
  "No samples yet.": "Brak pr\u00f3bek.",
  "None found.": "Nic nie znaleziono.",
  "Open desktop": "Otw\u00f3rz pulpit",
  "Open management": "Otw\u00f3rz zarz\u0105dzanie",
  "Organize paired devices on this controller.":
    "Uporz\u0105dkuj sparowane urz\u0105dzenia na tym kontrolerze.",
  Pair: "Sparuj",
  "Parent folder": "Folder nadrz\u0119dny",
  "Permissions on this computer": "Uprawnienia na tym komputerze",
  "Power actions require a host-local grant and operating system permission.":
    "Operacje zasilania wymagaj\u0105 zgody hosta i systemu operacyjnego.",
  Previous: "Poprzedni",
  Process: "Proces",
  Read: "Odczyt",
  "Reading displays\u2026": "Odczytywanie ekran\u00f3w\u2026",
  Receive: "Odbierz",
  "Recent alerts": "Ostatnie alerty",
  "Refresh processes": "Od\u015bwie\u017c procesy",
  "Register Relay for this user\u2019s desktop session.":
    "Zarejestruj Relay dla sesji pulpitu tego u\u017cytkownika.",

  "Remote files": "Pliki zdalne",
  "Remote host": "Host zdalny",
  "Remote management": "Zarz\u0105dzanie zdalne",
  "Remote power": "Zdalne zasilanie",
  "Remote processes": "Procesy zdalne",
  "Remove settings and history": "Usu\u0144 ustawienia i histori\u0119",
  "Remove workspace settings": "Usu\u0144 ustawienia obszaru roboczego",
  "Reset workspace data": "Zresetuj dane obszaru roboczego",
  "Restore defaults": "Przywr\u00f3\u0107 domy\u015blne",
  "Retry sampling": "Pon\u00f3w pr\u00f3bkowanie",
  "Review command": "Sprawd\u017a polecenie",
  Revoke: "Cofnij",
  "Revoke invitation": "Uniewa\u017cnij zaproszenie",
  Root: "G\u0142\u00f3wny",
  Run: "Uruchom",
  "Run command": "Uruchom polecenie",
  "Run this command on the selected remote computer?":
    "Uruchomi\u0107 to polecenie na wybranym zdalnym komputerze?",
  "Sample interval": "Odst\u0119p pr\u00f3bkowania",
  "Sampling system metrics\u2026": "Pr\u00f3bkowanie metryk systemu\u2026",
  "Save permissions": "Zapisz uprawnienia",
  "Save wake settings": "Zapisz ustawienia wybudzania",
  "Saved device \u00b7 currently unavailable":
    "Zapisane urz\u0105dzenie \u00b7 obecnie niedost\u0119pne",
  "Saved locally in plain text. Avoid passwords and tokens. Commands require confirmation in an authorized terminal.":
    "Zapisywane lokalnie jako zwyk\u0142y tekst. Unikaj hase\u0142 i token\u00f3w. Polecenia wymagaj\u0105 potwierdzenia w autoryzowanym terminalu.",
  "Scan network": "Skanuj sie\u0107",
  "Select a command": "Wybierz polecenie",
  "Select a controller": "Wybierz kontroler",
  "Select a display to inspect or assign a remote desktop. The arrangement follows the operating system.":
    "Wybierz ekran, aby go sprawdzi\u0107 lub przypisa\u0107 pulpit zdalny. Uk\u0142ad odpowiada ustawieniom systemu.",
  "Select a host": "Wybierz hosta",
  "Select a remote host to enable management.":
    "Wybierz hosta zdalnego, aby w\u0142\u0105czy\u0107 zarz\u0105dzanie.",
  "Self-hosted relay URL (optional)":
    "Adres w\u0142asnego serwera przeka\u017anikowego (opcjonalny)",
  "Send file": "Wy\u015blij plik",
  "Send wake packet": "Wy\u015blij pakiet wybudzania",
  "Share folder": "Udost\u0119pnij folder",
  "Shared libraries on this computer":
    "Biblioteki udost\u0119pnione na tym komputerze",
  "Shortcut registration requires the desktop application.":
    "Rejestracja skr\u00f3t\u00f3w wymaga aplikacji desktopowej.",
  "Shortcuts are registered.": "Skr\u00f3ty s\u0105 zarejestrowane.",
  "Showing the first 128 containers.":
    "Wy\u015bwietlono pierwsze 128 kontener\u00f3w.",
  "Showing the first 128 projects.":
    "Wy\u015bwietlono pierwsze 128 projekt\u00f3w.",
  "Showing the first 128 services.":
    "Wy\u015bwietlono pierwsze 128 us\u0142ug.",
  "Showing the first 128 tasks.": "Wy\u015bwietlono pierwsze 128 zada\u0144.",
  "Sleep host": "U\u015bpij hosta",
  Standard: "Standardowy",
  "Start in the tray": "Uruchom w zasobniku",
  "Start pairing service": "Uruchom us\u0142ug\u0119 parowania",
  "Startup and background": "Uruchamianie i praca w tle",
  "Stop desktop sessions, terminals and the pairing host before installing.":
    "Przed instalacj\u0105 zatrzymaj sesje pulpitu, terminale i hosta parowania.",
  "Stop pairing service": "Zatrzymaj us\u0142ug\u0119 parowania",
  "System default": "Domy\u015blne systemowe",
  "Temperature sensors are unavailable on this system.":
    "Czujniki temperatury s\u0105 niedost\u0119pne w tym systemie.",
  "Terminal shortcut": "Skr\u00f3t terminala",
  "Terminal shortcuts": "Skr\u00f3ty terminala",
  Terminate: "Zako\u0144cz",
  "The host has no shared libraries.": "Host nie udost\u0119pnia bibliotek.",
  "The host returned its first 1,024 processes.":
    "Host zwr\u00f3ci\u0142 pierwsze 1024 procesy.",
  "The system tray is unavailable on this desktop.":
    "Zasobnik systemowy jest niedost\u0119pny na tym pulpicie.",
  "This folder is empty.": "Ten folder jest pusty.",
  "Threshold crossings from devices with monitoring enabled.":
    "Przekroczenia prog\u00f3w na urz\u0105dzeniach z w\u0142\u0105czonym monitorowaniem.",
  "Trusted controllers": "Zaufane kontrolery",
  Ungrouped: "Bez grupy",
  "Wake host": "Wybud\u017a hosta",
  "Wake settings": "Ustawienia wybudzania",
  "Wake-on-LAN": "Wake-on-LAN",
  "Address added": "Dodano adres",
  "Could not reach device": "Nie można połączyć się z urządzeniem",
  "Internet device added": "Dodano urządzenie internetowe",
  "Computer paired": "Komputer sparowany",
  "Could not pair": "Nie udało się sparować",
  "Enter a valid HTTPS relay URL first":
    "Najpierw wpisz prawidłowy adres HTTPS serwera przekaźnikowego",
  "Could not create invitation": "Nie udało się utworzyć zaproszenia",
  "Invitation revoked": "Unieważniono zaproszenie",
  "Could not revoke invitation": "Nie udało się unieważnić zaproszenia",
  "Start the host on another computer, or enter its IP and pairing port below.":
    "Uruchom hosta na drugim komputerze lub wpisz poniżej jego adres IP i port parowania.",
  "Self-hosted tunnel": "Tunel na własnym serwerze",
  "Control channel": "Kanał sterowania",
  "Forget this computer?": "Zapomnieć ten komputer?",
  "This removes the saved pairing for this computer.":
    "Spowoduje to usunięcie zapisanego parowania tego komputera.",
  "Create a one-use invitation valid for 24 hours. This starts the pairing service if needed. Share it privately with the controller. Creating another revokes the previous one.":
    "Utwórz jednorazowe zaproszenie ważne przez 24 godziny. W razie potrzeby uruchomi to usługę parowania. Udostępnij je prywatnie kontrolerowi. Utworzenie kolejnego unieważnia poprzednie.",
  "Generated pairing invitation": "Utworzone zaproszenie do parowania",
  "Pairing ticket · select to copy":
    "Identyfikator parowania · zaznacz, aby skopiować",
  "Host listen address": "Adres nasłuchiwania hosta",
  "0.0.0.0:51820 (default)": "0.0.0.0:51820 (domyślny)",
  "Pairing request from": "Żądanie parowania od",
  "Revoke this controller?": "Cofnąć dostęp temu kontrolerowi?",
  "This controller will lose access to this computer.":
    "Ten kontroler utraci dostęp do tego komputera.",
  "Create invitation": "Utwórz zaproszenie",
  "Replace invitation": "Zastąp zaproszenie",
  "Pairing active": "Parowanie aktywne",
  Stopped: "Zatrzymano",
  Trusted: "Zaufane",
  Unpaired: "Niesparowane",
  discovered: "wykryto",
  connecting: "łączenie",
  pairing: "parowanie",
  connected: "połączono",
  reconnecting: "ponowne łączenie",
  failed: "błąd",
  "The host has no pairing address": "Host nie ma adresu parowania",
  "Sleep requested": "Wysłano żądanie uśpienia",
  "Put this host to sleep?": "Uśpić tego hosta?",
  "The host may stop responding until it wakes.":
    "Host może nie odpowiadać do czasu wybudzenia.",
  "Wake packet sent": "Wysłano pakiet wybudzania",
  "Enter a MAC address and wake destination":
    "Wpisz adres MAC i adres docelowy wybudzania",
  "Wake settings saved": "Zapisano ustawienia wybudzania",
  "Device MAC address": "Adres MAC urządzenia",
  "Device wake destination": "Adres docelowy wybudzania",
  "Checking for updates…": "Sprawdzanie aktualizacji…",
  "Downloading version": "Pobieranie wersji",
  "is verified and ready to install.":
    "została zweryfikowana i jest gotowa do instalacji.",
  "Preview import": "Podgląd importu",
  "Loading application information": "Ładowanie informacji o aplikacji",
  "Page content": "Zawartość strony",
  "Add by IP address": "Dodaj według adresu IP",
  "Device updates unavailable": "Aktualizacje urządzeń są niedostępne",
  "Host action failed": "Nie udało się wykonać działania hosta",
  "Could not pair computer": "Nie udało się sparować komputera",
  "Could not confirm pairing": "Nie udało się potwierdzić parowania",
  "Could not cancel pairing": "Nie udało się anulować parowania",
  "Could not retry connection": "Nie udało się ponowić połączenia",
  "Could not disconnect": "Nie udało się rozłączyć",
  "Could not forget computer": "Nie udało się usunąć zapisanego komputera",
};

/** Translate application-owned text. Preserve surrounding whitespace in JSX. */
export function translate(locale: Locale, text: string): string {
  if (locale === "en") return text;
  const match = /^(\s*)([\s\S]*?)(\s*)$/.exec(text);
  if (!match) return text;
  const key = match[2]?.replace(/\s+/g, " ") ?? "";
  const translated = Object.hasOwn(polish, key) ? polish[key] : undefined;
  return translated === undefined
    ? text
    : (match[1] ?? "") + translated + (match[3] ?? "");
}

export function readLocale(storage: Pick<Storage, "getItem">): Locale {
  try {
    return storage.getItem(LOCALE_KEY) === "pl" ? "pl" : "en";
  } catch {
    return "en";
  }
}
