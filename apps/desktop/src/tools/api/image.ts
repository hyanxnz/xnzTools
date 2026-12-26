// Types of the image backend calls and reports.

/** `image.palette`: dominant colors of an image, largest share first. */
export interface PaletteArgs {
  path: string;
  /** 1 to 32, default 6. Fewer come back when the image has fewer distinct colors. */
  count?: number;
}
export interface PaletteColor {
  /** `#rrggbb` */
  hex: string;
  /** Fraction of the visible pixels, 0 to 1. */
  share: number;
}
export type PaletteResult = PaletteColor[];

/** `image.compare`: how much and where two images differ. */
export interface CompareArgs {
  a: string;
  b: string;
  /** Differences of up to this many levels (0 to 255) do not count as changed. Default 0. */
  tolerance?: number;
}
export interface CompareResult {
  a: { width: number; height: number };
  b: { width: number; height: number };
  same_size: boolean;
  /** Same size and no visible difference in any pixel. */
  identical: boolean;
  /** The larger image was scaled down to the other's size before measuring. */
  scaled: boolean;
  /** The fields below are absent when the images have different proportions. `psnr` is in dB, null without any difference. */
  psnr?: number | null;
  /** 1 means structurally equal. */
  ssim?: number;
  changed_pixels?: number;
  /** 0 to 1. */
  changed_ratio?: number;
  /** First image faded, changes in red; at most 1600 px per side. */
  diff_png_base64?: string;
}

/** `image.platforms`: documented requirements behind the options of the `image.platform` tool. Takes no arguments. */
export interface Platform {
  /** Same as the `platform` option. */
  id: string;
  width: number;
  height: number;
  /** Only the longer side is fixed. */
  flexible: boolean;
  /** In order of preference, such as `PNG` or `JPEG`. */
  formats: string[];
  max_bytes: number | null;
  /** Official page the numbers come from, and the day they were checked. */
  source: string;
  verified: string;
}
export type PlatformsResult = Platform[];

/** Report of the `image.metadata` tool. */
export interface ImageMetadataReport {
  /** Titles are `image.metadata.r.<key>`. Empty groups are left out. */
  groups: { key: 'file' | 'camera' | 'exposure' | 'other'; rows: ImageMetadataRow[] }[];
  /** Decimal degrees. */
  gps?: { lat: number; lon: number };
  /** Texts are `image.metadata.r.warn_<code>`. */
  warnings: ('location' | 'serial' | 'author' | 'thumbnail' | 'ai_prompt' | 'text')[];
}
export interface ImageMetadataRow {
  /** Key of `image.metadata.r.<label>`; in the `other` group, a tag name to show as it is. */
  label: string;
  value: string;
}
