export type VideoProfile =
  "automatic" | "economy" | "balanced" | "highRefresh" | "ultraHd";

export const VIDEO_PROFILES: ReadonlyArray<{
  value: VideoProfile;
  label: string;
  description: string;
}> = [
  {
    value: "automatic",
    label: "Automatic",
    description: "Adjusts to measured network latency and display size.",
  },
  {
    value: "economy",
    label: "Low bandwidth",
    description: "Up to 30 frames per second with a lower bitrate.",
  },
  {
    value: "balanced",
    label: "Balanced",
    description: "Up to 60 frames per second.",
  },
  {
    value: "highRefresh",
    label: "High refresh",
    description:
      "Up to 144 frames per second on capable displays and hardware.",
  },
  {
    value: "ultraHd",
    label: "Ultra HD quality",
    description: "Up to 60 frames per second with a higher bitrate.",
  },
];
