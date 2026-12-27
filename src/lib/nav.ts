import {
  Activity,
  Server,
  Clipboard,
  Computer,
  FolderOpen,
  Keyboard,
  LayoutDashboard,
  Monitor,
  MonitorPlay,
  Settings,
  type LucideIcon,
} from "lucide-react";

/** A single sidebar navigation entry. */
export interface NavItem {
  /** Hash-router path, e.g. "/devices". */
  path: string;
  label: string;
  icon: LucideIcon;
}

/** A labelled group of navigation entries. */
export interface NavSection {
  id: string;
  label: string;
  items: NavItem[];
}

/**
 * The single source of truth for application navigation.
 * The sidebar renders from this list; tests assert against it.
 */
export const NAV_SECTIONS: NavSection[] = [
  {
    id: "workspace",
    label: "Workspace",
    items: [
      { path: "/overview", label: "Overview", icon: LayoutDashboard },
      { path: "/devices", label: "Devices", icon: Computer },
      { path: "/remote-desktop", label: "Remote Desktop", icon: MonitorPlay },
      { path: "/displays", label: "Displays", icon: Monitor },
    ],
  },
  {
    id: "transfer",
    label: "Transfer",
    items: [
      { path: "/files", label: "Files", icon: FolderOpen },
      { path: "/clipboard", label: "Clipboard", icon: Clipboard },
    ],
  },
  {
    id: "system",
    label: "System",
    items: [
      { path: "/system-monitor", label: "System Monitor", icon: Activity },
      { path: "/administration", label: "Administration", icon: Server },
      { path: "/shortcuts", label: "Shortcuts", icon: Keyboard },
      { path: "/settings", label: "Settings", icon: Settings },
    ],
  },
];

/** Every navigation path, flattened. Useful for tests and redirects. */
export const NAV_PATHS: string[] = NAV_SECTIONS.flatMap((section) =>
  section.items.map((item) => item.path),
);
