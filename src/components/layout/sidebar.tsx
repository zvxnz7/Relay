import { CircleStop } from "lucide-react";
import { useSession } from "@/hooks/use-session";
import { useLocale } from "@/hooks/use-locale";
import { Button } from "@/components/ui/button";
import { NavLink } from "react-router-dom";
import { cn } from "cn";
import { NAV_SECTIONS } from "@/lib/nav";
import { Brand } from "@/components/brand";
import { ThemeMenu } from "@/components/theme-menu";
import { Badge } from "@/components/ui/badge";
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "@/components/ui/tooltip";

/**
 * Compact primary navigation sidebar: brand, grouped page links, an honest
 * connectivity status and the appearance control.
 */
export function Sidebar() {
  const { active, session, run, busy, error } = useSession();
  const { t } = useLocale();
  return (
    <aside
      className="flex w-60 max-[760px]:w-14 shrink-0 flex-col border-r border-sidebar-border bg-sidebar"
      aria-label={t("Primary navigation")}
    >
      <div className="flex h-14 shrink-0 items-center gap-2.5 border-b border-sidebar-border px-4 max-[760px]:justify-center max-[760px]:px-2">
        <Brand />
        <span className="text-[13px] font-semibold tracking-tight text-sidebar-accent-foreground max-[760px]:sr-only">
          Relay
        </span>
        <Badge
          variant="outline"
          className="max-[760px]:sr-only ml-auto border-sidebar-border px-1.5 text-[10px] font-normal text-muted-foreground"
        >
          v{__APP_VERSION__}
        </Badge>
      </div>

      <nav
        className="flex-1 overflow-y-auto px-2.5 py-3"
        aria-label={t("Pages")}
      >
        {NAV_SECTIONS.map((section, sectionIndex) => (
          <div
            key={section.id}
            className={sectionIndex > 0 ? "mt-5" : undefined}
          >
            <h2 className="max-[760px]:sr-only px-2.5 pb-1.5 text-[11px] font-semibold text-muted-foreground/75">
              {t(section.label)}
            </h2>
            <div className="space-y-0.5">
              {section.items.map((item) => {
                const Icon = item.icon;
                return (
                  <NavLink
                    key={item.path}
                    to={item.path}
                    title={t(item.label)}
                    aria-label={t(item.label)}
                    className={({ isActive }) =>
                      cn(
                        "group relative flex max-[760px]:justify-center max-[760px]:px-2 items-center gap-2.5 rounded-md py-1.5 pr-2.5 pl-3 text-[13px] font-medium transition-colors duration-150",
                        isActive
                          ? "bg-sidebar-accent text-sidebar-accent-foreground"
                          : "text-sidebar-foreground hover:bg-sidebar-accent/55 hover:text-sidebar-accent-foreground",
                      )
                    }
                  >
                    {({ isActive }) => (
                      <>
                        <span
                          aria-hidden
                          className={cn(
                            "absolute top-1/2 left-0 h-4 w-0.5 -translate-y-1/2 rounded-full bg-primary transition-opacity duration-150",
                            isActive ? "opacity-100" : "opacity-0",
                          )}
                        />
                        <Icon
                          aria-hidden
                          className={cn(
                            "size-4 shrink-0 transition-colors duration-150",
                            isActive
                              ? "text-primary"
                              : "text-muted-foreground group-hover:text-sidebar-accent-foreground",
                          )}
                        />
                        <span className="truncate max-[760px]:sr-only">
                          {t(item.label)}
                        </span>
                      </>
                    )}
                  </NavLink>
                );
              })}
            </div>
          </div>
        ))}
      </nav>

      <div className="shrink-0 space-y-1 border-t border-sidebar-border p-2.5">
        <TooltipProvider>
          <Tooltip>
            <TooltipTrigger asChild>
              <div className="flex items-center gap-2 rounded-md px-2.5 py-1.5 text-xs text-muted-foreground">
                <span className="relative flex size-2" aria-hidden>
                  <span className="absolute inline-flex size-2 animate-pulse rounded-full bg-warning/60" />
                  <span className="relative inline-flex size-2 rounded-full bg-warning" />
                </span>
                <span className="max-[760px]:sr-only">
                  {active
                    ? session?.phase === "connecting"
                      ? t("Connecting…")
                      : session?.host
                        ? t("Sharing desktop")
                        : t("Viewing desktop")
                    : error
                      ? t("Session unavailable")
                      : t("Local only")}
                </span>
              </div>
            </TooltipTrigger>
            <TooltipContent side="top">
              {error ||
                session?.detail ||
                t("Start a paired session in Remote Desktop.")}
            </TooltipContent>
          </Tooltip>
        </TooltipProvider>
        {active && (
          <Button
            variant="destructive"
            className="w-full"
            disabled={busy}
            onClick={() => void run("session_stop")}
          >
            <CircleStop
              className="hidden size-4 max-[760px]:block"
              aria-hidden
            />
            <span className="max-[760px]:sr-only">{t("End all sessions")}</span>
          </Button>
        )}
        <ThemeMenu />
      </div>
    </aside>
  );
}
