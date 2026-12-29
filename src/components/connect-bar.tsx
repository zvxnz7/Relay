import { useState } from "react";
import { ArrowRight, LoaderCircle, Search } from "lucide-react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useLocale } from "@/hooks/use-locale";
import { resolveTarget } from "@/lib/connect-target";
import {
  addDevice,
  errorMessage,
  pairByDeviceId,
  type DeviceView,
} from "@/lib/tauri";

interface ConnectProps {
  devices: DeviceView[];
  local?: string;
  busy: boolean;
  activate: (device: DeviceView) => Promise<void>;
  refresh: () => void;
}

export function ConnectBar({
  devices,
  local,
  busy,
  activate,
  refresh,
}: ConnectProps) {
  const { t } = useLocale();
  const [value, setValue] = useState("");
  const [error, setError] = useState("");
  const [loading, setLoading] = useState(false);
  const label = t("Relay ID or IP address");
  async function submit() {
    if (!value.trim() || loading || busy) return;
    setError("");
    const target = resolveTarget(value, devices, local);
    if (target.error) {
      setError(t(target.error));
      return;
    }
    setLoading(true);
    try {
      if (target.device?.pairingCode) {
        setError(t("Compare codes on the computer tile first."));
        return;
      }
      if (target.device) await activate(target.device);
      else if (target.id) await pairByDeviceId(target.id);
      else if (target.address) {
        const id = await addDevice(target.address);
        if (id === local) {
          setError(t("That is your own Relay ID."));
          return;
        }
        const trusted = devices.find(
          (d) => d.deviceId === id && d.trusted && !d.pairingCode,
        );
        if (trusted)
          await activate({
            ...trusted,
            endpoint: target.address,
            internet: false,
          });
        else await pairByDeviceId(id);
      }
      setValue("");
      refresh();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setLoading(false);
    }
  }
  return (
    <form
      className="min-w-0 flex-1"
      aria-label={t("Quick connect")}
      onSubmit={(event) => {
        event.preventDefault();
        void submit();
      }}
    >
      <div className="flex items-center gap-2 rounded-xl border border-input bg-card p-1.5 pl-4 shadow-xs focus-within:border-primary focus-within:ring-2 focus-within:ring-primary/15">
        <Search
          aria-hidden
          className="size-[18px] shrink-0 text-muted-foreground"
        />
        <Input
          className="h-9 border-none bg-transparent px-1 text-sm shadow-none focus-visible:ring-0 dark:bg-transparent"
          placeholder={label}
          aria-label={label}
          spellCheck={false}
          autoComplete="off"
          disabled={loading}
          value={value}
          onChange={(event) => {
            setValue(event.target.value);
            setError("");
          }}
        />
        <Button
          disabled={!value.trim() || busy || loading}
          className="h-9 px-4 disabled:opacity-70"
        >
          {loading ? <LoaderCircle className="animate-spin" /> : <ArrowRight />}
          {t("Connect")}
        </Button>
      </div>
      {error && (
        <p role="alert" className="mt-2 text-sm text-destructive">
          {error}
        </p>
      )}
    </form>
  );
}
