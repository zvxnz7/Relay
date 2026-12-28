// Viewer preferences never authorize a host. Only its local approval can do that.
export function readControl(peer: string) {
  const value = localStorage.getItem("relay.viewer.control." + peer);
  return value === null ? undefined : value === "true";
}
export function saveControl(peer: string, enabled: boolean) {
  localStorage.setItem("relay.viewer.control." + peer, String(enabled));
}
export function canRouteInput(os: string) {
  return os === "windows";
}
