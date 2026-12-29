import { useState } from "react";
import { ChevronDown, CircleStop, PanelsTopLeft, Wrench } from "lucide-react";
import { NavLink, useLocation } from "react-router-dom";
import { cn } from "cn";
import { useLocale } from "@/hooks/use-locale";
import { useSession } from "@/hooks/use-session";
import { NAV_SECTIONS, type NavItem } from "@/lib/nav";
import { Brand } from "@/components/brand";
import { ThemeMenu } from "@/components/theme-menu";
import { Button } from "@/components/ui/button";

function Destination({ item }: { item: NavItem }) {
  const { t } = useLocale();
  const Icon = item.icon;
  return (
    <NavLink
      to={item.path}
      title={t(item.label)}
      aria-label={t(item.label)}
      className={({ isActive }) =>
        cn(
          "flex h-9 items-center gap-3 rounded-lg px-3 text-[13px] font-medium transition-colors max-[900px]:justify-center max-[900px]:px-0",
          isActive
            ? "bg-primary/12 text-sidebar-primary"
            : "text-sidebar-foreground hover:bg-sidebar-accent hover:text-foreground",
        )
      }
    >
      <Icon aria-hidden className="size-[17px] shrink-0" strokeWidth={1.8} />
      <span className="truncate max-[900px]:sr-only">{t(item.label)}</span>
    </NavLink>
  );
}

export function Sidebar() {
  const { active, session, run, busy, error } = useSession();
  const { t } = useLocale();
  const { pathname } = useLocation();
  const [expanded, setExpanded] = useState<boolean>();
  const toolsActive = NAV_SECTIONS.find(
    (section) => section.id === "tools",
  )?.items.some((item) => item.path === pathname);
  const open = expanded ?? toolsActive;
  return (
    <aside
      aria-label={t("Primary navigation")}
      className="flex w-[204px] shrink-0 flex-col border-r border-sidebar-border bg-sidebar max-[900px]:w-16"
    >
      <div className="flex h-[68px] shrink-0 items-center gap-2.5 px-5 max-[900px]:justify-center max-[900px]:px-0">
        <Brand className="size-7" />
        <span className="text-[19px] font-semibold tracking-tight max-[900px]:sr-only">
          Relay
        </span>
      </div>
      <nav
        className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto px-3 pb-2"
        aria-label={t("Pages")}
      >
        {NAV_SECTIONS.map((section) => (
          <div
            key={section.id}
            className={cn(
              "space-y-1",
              section.id === "preferences" && "mt-auto pt-3",
              section.id === "tools" && "border-t border-sidebar-border pt-3",
            )}
          >
            {section.id === "tools" && (
              <Button
                variant="ghost"
                title={t("Tools")}
                aria-expanded={!!open}
                aria-controls="tool-links"
                aria-label={t("Tools")}
                className="h-9 w-full justify-start gap-3 px-3 text-[13px] text-sidebar-foreground max-[900px]:justify-center max-[900px]:px-0"
                onClick={() => setExpanded(!open)}
              >
                <Wrench className="size-[17px]" strokeWidth={1.8} />
                <span className="max-[900px]:sr-only">{t("Tools")}</span>
                <ChevronDown
                  className={cn(
                    "ml-auto size-3.5 max-[900px]:hidden",
                    open && "rotate-180",
                  )}
                />
              </Button>
            )}
            <div
              id={section.id === "tools" ? "tool-links" : undefined}
              className="space-y-1"
              hidden={section.id === "tools" && !open}
            >
              {section.items.map((item) => (
                <Destination item={item} key={item.path} />
              ))}
            </div>
          </div>
        ))}
      </nav>
      <div className="space-y-2 border-t border-sidebar-border p-3">
        {(active || error) && (
          <div
            title={error || session?.detail}
            className="flex items-center gap-2 px-2 text-xs text-muted-foreground"
          >
            <PanelsTopLeft className="size-4 shrink-0 text-primary" />
            <span className="max-[900px]:sr-only">
              {error ||
                t(
                  session?.phase === "connecting"
                    ? "Connecting…"
                    : session?.host
                      ? "Sharing desktop"
                      : "Viewing desktop",
                )}
            </span>
          </div>
        )}
        {active && (
          <Button
            variant="destructive"
            className="w-full"
            disabled={busy}
            onClick={() => void run("session_stop")}
            title={t("End all sessions")}
          >
            <CircleStop />
            <span className="max-[900px]:sr-only">{t("End all sessions")}</span>
          </Button>
        )}
        <ThemeMenu />
      </div>
    </aside>
  );
}
