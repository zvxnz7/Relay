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

/** Navigate the physical layout, independent of OS enumeration order. */
export function adjacentDisplay(
  displays: MonitorOption[],
  current: MonitorOption,
  key: string,
  disabled: string[],
) {
  const horizontal = key === "ArrowLeft" || key === "ArrowRight";
  if (!horizontal && key !== "ArrowUp" && key !== "ArrowDown") return;
  const direction = key === "ArrowLeft" || key === "ArrowUp" ? -1 : 1;
  let best: MonitorOption | undefined;
  let distance = Infinity;
  for (const d of displays) {
    if (d.id === current.id || disabled.includes(d.id)) continue;
    const dx = d.x - current.x + (d.width - current.width) / 2;
    const dy = d.y - current.y + (d.height - current.height) / 2;
    const ahead = direction * (horizontal ? dx : dy);
    const offset = Math.abs(horizontal ? dy : dx);
    if (ahead <= 0 || offset > ahead) continue;
    const score = ahead + offset * 2;
    if (score < distance) {
      best = d;
      distance = score;
    }
  }
  return best;
}
