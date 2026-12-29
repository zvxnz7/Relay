import { IncomingPairing } from "@/components/incoming-pairing";
import { Suspense, useEffect, useRef } from "react";
import { SessionContext, useSessionManager } from "@/hooks/use-session";
import { Outlet, useLocation } from "react-router-dom";
import { Sidebar } from "@/components/layout/sidebar";
import { AdminSampler } from "@/hooks/use-admin-workspace";
import { useLocale } from "@/hooks/use-locale";
import { NAV_SECTIONS } from "@/lib/nav";

/**
 * The persistent application frame: compact sidebar plus the routed page
 * area. Re-keying the content wrapper per route replays the subtle
 * page-enter transition on every navigation.
 */
export function AppShell() {
  const location = useLocation();
  const { t } = useLocale();
  const mainRef = useRef<HTMLElement>(null);
  const previousPath = useRef(location.pathname);
  const pageLabel = NAV_SECTIONS.flatMap((section) => section.items).find(
    (item) => item.path === location.pathname,
  )?.label;

  useEffect(() => {
    if (previousPath.current !== location.pathname) {
      previousPath.current = location.pathname;
      mainRef.current?.focus({ preventScroll: true });
    }
  }, [location.pathname]);

  const manager = useSessionManager();
  return (
    <SessionContext.Provider value={manager}>
      <AdminSampler />
      <div className="flex h-dvh w-full overflow-hidden bg-background text-foreground">
        <a
          href="#main-content"
          onClick={(event) => {
            event.preventDefault();
            mainRef.current?.focus();
          }}
          className="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:left-2 focus:z-50 focus:rounded-md focus:bg-background focus:p-3 focus:ring-2 focus:ring-ring"
        >
          {t("Skip to main content")}
        </a>
        <Sidebar />
        <div className="flex min-w-0 flex-1 flex-col">
          <IncomingPairing />
          <main
            ref={mainRef}
            id="main-content"
            aria-label={pageLabel ? t(pageLabel) : t("Page content")}
            tabIndex={-1}
            key={location.pathname}
            className="animate-page-enter min-w-0 flex-1 overflow-y-auto outline-none"
          >
            <Suspense
              fallback={
                <div
                  role="status"
                  className="p-6 text-sm text-muted-foreground"
                >
                  {t("Loading page…")}
                </div>
              }
            >
              <Outlet />
            </Suspense>
          </main>
        </div>
      </div>
    </SessionContext.Provider>
  );
}
