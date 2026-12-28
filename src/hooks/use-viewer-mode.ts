import { useState } from "react";
const key = "relay.viewer.windowed";
export function useViewerMode() {
  const [windowed, setWindowed] = useState(
    () => localStorage.getItem(key) === "true",
  );
  function choose(value: boolean) {
    localStorage.setItem(key, String(value));
    setWindowed(value);
  }
  return { windowed, choose };
}
