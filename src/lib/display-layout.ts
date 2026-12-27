import type { MonitorOption } from "@/hooks/use-session";

/** Physical coordinates are preserved, including displays left of the origin. */
export function displayBounds(displays: MonitorOption[]) {
  if (!displays.length) return null;
  const left = Math.min(...displays.map((d) => d.x));
  const top = Math.min(...displays.map((d) => d.y));
  const width = Math.max(...displays.map((d) => d.x + d.width)) - left;
  const height = Math.max(...displays.map((d) => d.y + d.height)) - top;
  return width > 0 && height > 0 ? { left, top, width, height } : null;
}
