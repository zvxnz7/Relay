import { VIDEO_PROFILES } from "@/lib/video";
import type { VideoProfile } from "@/lib/video";
import { useLocale } from "@/hooks/use-locale";

export function VideoOptions({
  value,
  onChange,
}: {
  value: VideoProfile;
  onChange: (value: VideoProfile) => void;
}) {
  const { t } = useLocale();
  const selected = VIDEO_PROFILES.find((profile) => profile.value === value);
  return (
    <label className="block space-y-1">
      <span>{t("Streaming profile")}</span>
      <select
        className="h-9 w-full rounded-md border bg-background px-3 text-sm"
        value={value}
        onChange={(event) => onChange(event.target.value as VideoProfile)}
      >
        {VIDEO_PROFILES.map((profile) => (
          <option key={profile.value} value={profile.value}>
            {t(profile.label)}
          </option>
        ))}
      </select>
      <span className="block text-xs text-muted-foreground">
        {selected && t(selected.description)}{" "}
        {t("Actual frame rate depends on capture and encoding.")}
      </span>
    </label>
  );
}
