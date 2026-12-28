import { createContext } from "react";
import type { useHostManager } from "@/hooks/use-host";

// Keep context identity stable when localized hooks are hot-reloaded.
export const HostContext = createContext<ReturnType<
  typeof useHostManager
> | null>(null);
