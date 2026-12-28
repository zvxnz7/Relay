import { HostContext } from "@/lib/host-context";
import { useHostManager } from "@/hooks/use-host";
import { lazy } from "react";
import { HashRouter, Navigate, Route, Routes } from "react-router-dom";
import { ThemeProvider } from "next-themes";
import { LocaleProvider } from "@/components/locale-provider";
import { Toaster } from "@/components/ui/sonner";
import { ScreenSwitchNotifications } from "@/components/screen-switch-notifications";
import { AppShell } from "@/components/layout/app-shell";
import { OverviewPage } from "@/pages/overview";
import { NotFoundPage } from "@/pages/not-found";

const DevicesPage = lazy(() =>
  import("@/pages/devices").then((m) => ({ default: m.DevicesPage })),
);
const RemoteDesktopPage = lazy(() =>
  import("@/pages/remote-desktop").then((m) => ({
    default: m.RemoteDesktopPage,
  })),
);
const DisplaysPage = lazy(() =>
  import("@/pages/displays").then((m) => ({ default: m.DisplaysPage })),
);
const FilesPage = lazy(() =>
  import("@/pages/files").then((m) => ({ default: m.FilesPage })),
);
const ClipboardPage = lazy(() =>
  import("@/pages/clipboard").then((m) => ({ default: m.ClipboardPage })),
);
const SystemMonitorPage = lazy(() =>
  import("@/pages/system-monitor").then((m) => ({
    default: m.SystemMonitorPage,
  })),
);
const AdministrationPage = lazy(() =>
  import("@/pages/administration").then((m) => ({
    default: m.AdministrationPage,
  })),
);
const ShortcutsPage = lazy(() =>
  import("@/pages/shortcuts").then((m) => ({ default: m.ShortcutsPage })),
);
const SettingsPage = lazy(() =>
  import("@/pages/settings").then((m) => ({ default: m.SettingsPage })),
);

/**
 * Application root: theme provider, hash-based routing (robust inside the
 * Tauri webview) and the shared application shell.
 */
function DesktopShell() {
  const host = useHostManager();
  return (
    <HostContext.Provider value={host}>
      <AppShell />
    </HostContext.Provider>
  );
}

export default function App() {
  return (
    <LocaleProvider>
      <ThemeProvider attribute="class" defaultTheme="dark" enableSystem>
        <HashRouter>
          <Routes>
            <Route element={<DesktopShell />}>
              <Route index element={<Navigate to="/overview" replace />} />
              <Route path="overview" element={<OverviewPage />} />
              <Route path="devices" element={<DevicesPage />} />
              <Route path="remote-desktop" element={<RemoteDesktopPage />} />
              <Route path="displays" element={<DisplaysPage />} />
              <Route path="files" element={<FilesPage />} />
              <Route path="clipboard" element={<ClipboardPage />} />
              <Route path="system-monitor" element={<SystemMonitorPage />} />
              <Route path="administration" element={<AdministrationPage />} />
              <Route path="shortcuts" element={<ShortcutsPage />} />
              <Route path="settings" element={<SettingsPage />} />
              <Route path="*" element={<NotFoundPage />} />
            </Route>
          </Routes>
        </HashRouter>
        <Toaster position="bottom-right" />
        <ScreenSwitchNotifications />
      </ThemeProvider>
    </LocaleProvider>
  );
}
