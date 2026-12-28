import { readControl } from "@/lib/control-preference";
import { useViewerMode } from "@/hooks/use-viewer-mode";
import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { toast } from "sonner";
import { useSession } from "@/hooks/use-session";
import { useLocale } from "@/hooks/use-locale";
import { quickConnect, errorMessage } from "@/lib/tauri";

export function useQuickConnect(adding = false) {
  const mode = useViewerMode();
  const navigate = useNavigate();
  const { t } = useLocale();
  const { refresh } = useSession();
  const [connecting, setConnecting] = useState("");
  const [failure, setFailure] = useState<{ peer: string; message: string }>();
  async function connect(peer: string, address: string) {
    if (adding || connecting) return;

    try {
      setConnecting(peer);
      setFailure(undefined);
      const preference = readControl(peer);
      const control = await quickConnect(
        peer,
        address,
        undefined,
        undefined,
        mode.windowed,
        preference,
      );
      if (!control && preference !== false)
        toast.info(t("This controller supports viewing only."));
      void refresh();
      navigate(`/remote-desktop?device=${peer}`);
    } catch (error) {
      setFailure({ peer, message: errorMessage(error) });
    } finally {
      setConnecting("");
    }
  }

  return { connecting, failure, connect, mode };
}
