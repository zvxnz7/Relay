import { HashRouter, Navigate, Route, Routes } from "react-router-dom";
import { ThemeProvider } from "next-themes";
import { Toaster } from "@/components/ui/sonner";
import { AppShell } from "@/components/layout/app-shell";
import { OverviewPage } from "@/pages/overview";
import { DevicesPage } from "@/pages/devices";
import { RemoteDesktopPage } from "@/pages/remote-desktop";
import { DisplaysPage } from "@/pages/displays";
import { FilesPage } from "@/pages/files";
import { ClipboardPage } from "@/pages/clipboard";
import { SystemMonitorPage } from "@/pages/system-monitor";
import { ShortcutsPage } from "@/pages/shortcuts";
import { SettingsPage } from "@/pages/settings";
import { NotFoundPage } from "@/pages/not-found";

/**
 * Application root: theme provider, hash-based routing (robust inside the
 * Tauri webview) and the shared application shell.
 */
export default function App() {
  return (
    <ThemeProvider attribute="class" defaultTheme="dark" enableSystem>
      <HashRouter>
        <Routes>
          <Route element={<AppShell />}>
            <Route index element={<Navigate to="/overview" replace />} />
            <Route path="overview" element={<OverviewPage />} />
            <Route path="devices" element={<DevicesPage />} />
            <Route path="remote-desktop" element={<RemoteDesktopPage />} />
            <Route path="displays" element={<DisplaysPage />} />
            <Route path="files" element={<FilesPage />} />
            <Route path="clipboard" element={<ClipboardPage />} />
            <Route path="system-monitor" element={<SystemMonitorPage />} />
            <Route path="shortcuts" element={<ShortcutsPage />} />
            <Route path="settings" element={<SettingsPage />} />
            <Route path="*" element={<NotFoundPage />} />
          </Route>
        </Routes>
      </HashRouter>
      <Toaster position="bottom-right" />
    </ThemeProvider>
  );
}
