import { Suspense } from "react";
import { SessionContext, useSessionManager } from "@/hooks/use-session";
import { Outlet, useLocation } from "react-router-dom";
import { Sidebar } from "@/components/layout/sidebar";
import { AdminSampler } from "@/hooks/use-admin-workspace";
import { useLocale } from "@/hooks/use-locale";

/**
 * The persistent application frame: compact sidebar plus the routed page
 * area. Re-keying the content wrapper per route replays the subtle
 * page-enter transition on every navigation.
 */
export function AppShell() {
  const location = useLocation();
  const { t } = useLocale();

  const manager = useSessionManager();
  return (
    <SessionContext.Provider value={manager}>
      <AdminSampler />
      <div className="flex h-dvh w-full overflow-hidden bg-background text-foreground">
        <a
          href="#main-content"
          onClick={(event) => {
            event.preventDefault();
            document.getElementById("main-content")?.focus();
          }}
          className="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:left-2 focus:z-50 focus:rounded-md focus:bg-background focus:p-3 focus:ring-2 focus:ring-ring"
        >
          {t("Skip to main content")}
        </a>
        <Sidebar />
        <main
          id="main-content"
          tabIndex={-1}
          key={location.pathname}
          className="animate-page-enter min-w-0 flex-1 overflow-y-auto"
        >
          <Suspense
            fallback={
              <div role="status" className="p-6 text-sm text-muted-foreground">
                {t("Loading page…")}
              </div>
            }
          >
            <Outlet />
          </Suspense>
        </main>
      </div>
    </SessionContext.Provider>
  );
}
