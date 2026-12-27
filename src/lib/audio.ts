export interface AudioOptions {
  quality: "low" | "standard" | "high";
  volume: number;
  muted: boolean;
  device: string | null;
  microphoneDevice: string | null;
}

export const DEFAULT_AUDIO: AudioOptions = {
  quality: "standard",
  volume: 100,
  muted: false,
  device: null,
  microphoneDevice: null,
};
