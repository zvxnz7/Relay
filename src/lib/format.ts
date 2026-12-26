/** Map an OS family key (Rust `std::env::consts::OS`) to a display name. */
export function osDisplayName(os: string): string {
  switch (os) {
    case "windows":
      return "Windows";
    case "macos":
      return "macOS";
    case "linux":
      return "Linux";
    default:
      return os.charAt(0).toUpperCase() + os.slice(1);
  }
}

/** Format a resolution as "1920 × 1080". */
export function formatResolution(width: number, height: number): string {
  return `${width} × ${height}`;
}
