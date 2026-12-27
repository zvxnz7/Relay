import { Suspense } from "react";
import { SessionContext, useSessionManager } from "@/hooks/use-session";
import { Outlet, useLocation } from "react-router-dom";
import { Sidebar } from "@/components/layout/sidebar";
import { AdminSampler } from "@/hooks/use-admin-workspace";

/**
 * The persistent application frame: compact sidebar plus the routed page
 * area. Re-keying the content wrapper per route replays the subtle
 * page-enter transition on every navigation.
 */
export function AppShell() {
  const location = useLocation();

  const manager = useSessionManager();
  return (
    <SessionContext.Provider value={manager}>
      <AdminSampler />
      <div className="flex h-dvh w-full overflow-hidden bg-background text-foreground">
        <Sidebar />
        <main
          key={location.pathname}
          className="animate-page-enter min-w-0 flex-1 overflow-y-auto"
        >
          <Suspense
            fallback={
              <div role="status" className="p-6 text-sm text-muted-foreground">
                Loading page…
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
