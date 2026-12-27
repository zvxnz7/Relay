import { VIDEO_PROFILES } from "@/lib/video";
import type { VideoProfile } from "@/lib/video";

export function VideoOptions({
  value,
  onChange,
}: {
  value: VideoProfile;
  onChange: (value: VideoProfile) => void;
}) {
  const selected = VIDEO_PROFILES.find((profile) => profile.value === value);
  return (
    <label className="block space-y-1">
      <span>Streaming profile</span>
      <select
        className="h-9 w-full rounded-md border bg-background px-3 text-sm"
        value={value}
        onChange={(event) => onChange(event.target.value as VideoProfile)}
      >
        {VIDEO_PROFILES.map((profile) => (
          <option key={profile.value} value={profile.value}>
            {profile.label}
          </option>
        ))}
      </select>
      <span className="block text-xs text-muted-foreground">
        {selected?.description} Actual frame rate depends on capture and
        encoding.
      </span>
    </label>
  );
}
