// Backend calls of the media crate (audio and video, through FFmpeg).

/** `media.status`: whether FFmpeg is available and what it can do here. Takes no arguments. */
export type MediaStatusArgs = Record<string, never>;
export interface MediaStatusResult {
  /** False also when the FFmpeg found is too old to use. */
  installed: boolean;
  version: string | null;
  /** Full path of the ffmpeg program in use. */
  path: string | null;
  /** `component`: installed by the app. `path`: found on the system's PATH. */
  source: "component" | "path" | null;
  /** FFmpeg encoder names proven to work on this graphics card, such as `h264_nvenc`. */
  gpu_encoders: string[];
}

/** `media.platforms`: limits behind `video.platform`, with where and when each was checked. Takes no arguments. */
export type MediaPlatformsArgs = Record<string, never>;
export type MediaPlatformsResult = MediaPlatform[];
export interface MediaPlatform {
  /** Option of the `platform` parameter. */
  id: string;
  max_bytes: number;
  /** Limit for the shorter side of the picture, in pixels. */
  max_short_side: number | null;
  max_seconds: number | null;
  max_fps: number | null;
  container: string;
  video_codec: string;
  audio: boolean;
  /** URL. */
  source: string;
  /** `YYYY-MM-DD`. */
  verified: string;
}
