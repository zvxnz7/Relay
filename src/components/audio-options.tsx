import { Localized } from "@/components/localized";
import { useLocale } from "@/hooks/use-locale";
import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { Switch } from "@/components/ui/switch";
import { errorMessage } from "@/lib/tauri";
import type { AudioOptions } from "@/lib/audio";

export function AudioOptionsPanel({
  host,
  microphone,
  value,
  onChange,
}: {
  host: boolean;
  microphone: boolean;
  value: AudioOptions;
  onChange: (value: AudioOptions) => void;
}) {
  const { t } = useLocale();
  const [devices, setDevices] = useState<string[]>([]);
  const [failure, setFailure] = useState("");

  useEffect(() => {
    let active = true;
    void invoke<string[]>(
      microphone && !host ? "audio_inputs" : "audio_outputs",
    ).then(
      (outputs) => {
        if (active) setDevices(outputs);
      },
      (error: unknown) => {
        if (active) setFailure(errorMessage(error));
      },
    );
    return () => {
      active = false;
    };
  }, [host, microphone]);

  return (
    <div className="space-y-3 rounded-lg border p-3 text-sm">
      <label className="block space-y-1">
        <span>
          {t(
            microphone && !host
              ? "Microphone input"
              : host && !microphone
                ? "Capture output device"
                : "Playback device",
          )}
        </span>
        <select
          className="h-9 w-full rounded-md border bg-background px-3"
          value={
            (microphone && !host ? value.microphoneDevice : value.device) ?? ""
          }
          onChange={(event) =>
            onChange({
              ...value,
              [microphone && !host ? "microphoneDevice" : "device"]:
                event.target.value || null,
            })
          }
        >
          <option value="">{t("System default")}</option>
          {devices.map((device, index) => (
            <option key={`${device}-${index}`} value={device}>
              {device}
            </option>
          ))}
        </select>
      </label>
      {failure && (
        <p role="status" className="text-xs text-muted-foreground">
          <Localized text={"Device list unavailable ·"} /> {failure}
        </p>
      )}
      <label className="block space-y-1">
        <span>
          <Localized text={"Audio quality"} />
        </span>
        <select
          className="h-9 w-full rounded-md border bg-background px-3"
          value={value.quality}
          onChange={(event) =>
            onChange({
              ...value,
              quality: event.target.value as AudioOptions["quality"],
            })
          }
        >
          <option value="low">{t("Low bandwidth")}</option>
          <option value="standard">{t("Standard")}</option>
          <option value="high">{t("High quality")}</option>
        </select>
      </label>
      {(!host || microphone) && (
        <>
          <label className="block space-y-1">
            <span>
              {t("Playback volume")} · {value.volume}%
            </span>
            <input
              className="w-full accent-primary"
              type="range"
              min={0}
              max={100}
              value={value.volume}
              onChange={(event) =>
                onChange({ ...value, volume: Number(event.target.value) })
              }
            />
          </label>
          <label className="flex items-center justify-between">
            <span>
              <Localized text={"Mute playback"} />
            </span>
            <Switch
              checked={value.muted}
              onCheckedChange={(muted) => onChange({ ...value, muted })}
            />
          </label>
        </>
      )}
    </div>
  );
}
