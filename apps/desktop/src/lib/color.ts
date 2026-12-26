/** Color math. Channels are 0..1 unless noted. */
export type RGB = [number, number, number];
export type RGBA = [number, number, number, number];

const clamp = (v: number, a = 0, b = 1) => Math.min(b, Math.max(a, v));
const hex2 = (v: number) =>
  Math.round(clamp(v) * 255)
    .toString(16)
    .padStart(2, "0");

export const toHex = ([r, g, b, a = 1]: number[]) => `#${hex2(r!)}${hex2(g!)}${hex2(b!)}${a < 1 ? hex2(a) : ""}`;

/** Parses hex, rgb(), hsl(), hsv(), cmyk(), oklch(), oklab() and bare `r, g, b` triplets. */
export function parseColor(s: string): RGBA | null {
  const q = s.trim().toLowerCase();
  const h = /^#?([\da-f]{3,4}|[\da-f]{6}|[\da-f]{8})$/.exec(q)?.[1];
  // A bare "123" or "1234" is far more likely to be a number than a color.
  if (h && (q.startsWith("#") || (h.length >= 6 && /[a-f]/.test(h)))) {
    const full = h.length <= 4 ? [...h].map((c) => c + c).join("") : h;
    const n = (i: number) => Number.parseInt(full.slice(i, i + 2), 16) / 255;
    return [n(0), n(2), n(4), full.length === 8 ? n(6) : 1];
  }
  const m = /^(rgba?|hsla?|hsv|hsb|cmyk|oklch|oklab)?\s*\(?\s*([-\d.%°,/\s]+(?:deg)?[-\d.%°,/\s]*)\)?$/.exec(q);
  if (!m?.[2]) return null;
  const parts = m[2]
    .replace(/deg/g, "")
    .split(/[\s,/]+/)
    .filter(Boolean);
  const kind = m[1] ?? "";
  if (parts.length < 3 || parts.length > 5 || (!kind && parts.length !== 3)) return null;
  const v = parts.map((p) => Number.parseFloat(p));
  if (v.some((x) => !Number.isFinite(x))) return null;
  const pct = (i: number) => parts[i]!.endsWith("%");
  const alpha = (i: number) => (v[i] === undefined ? 1 : clamp(pct(i) ? v[i]! / 100 : v[i]!));
  const unit = (i: number) => clamp(v[i]! / 100);
  switch (kind) {
    case "hsl":
    case "hsla":
      return [...hslToRgb([v[0]!, unit(1), unit(2)]), alpha(3)];
    case "hsv":
    case "hsb":
      return [...hsvToRgb([v[0]!, unit(1), unit(2)]), 1];
    case "cmyk": {
      if (v.length < 4) return null;
      const k = unit(3);
      return [(1 - unit(0)) * (1 - k), (1 - unit(1)) * (1 - k), (1 - unit(2)) * (1 - k), 1];
    }
    case "oklch": {
      const l = pct(0) ? v[0]! / 100 : v[0]!;
      const a = (v[2]! * Math.PI) / 180;
      return [...oklabToRgb([l, v[1]! * Math.cos(a), v[1]! * Math.sin(a)]), alpha(3)];
    }
    case "oklab":
      return [...oklabToRgb([pct(0) ? v[0]! / 100 : v[0]!, v[1]!, v[2]!]), alpha(3)];
    default: {
      if (v.slice(0, 3).some((x) => x < 0 || x > 255)) return null;
      const c = (i: number) => (pct(i) ? v[i]! / 100 : v[i]! / 255);
      return [clamp(c(0)), clamp(c(1)), clamp(c(2)), alpha(3)];
    }
  }
}

export function rgbToHsl([r, g, b]: RGB): RGB {
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  const d = max - min;
  return [hue(r, g, b, max, d), d === 0 ? 0 : d / (1 - Math.abs(2 * l - 1)), l];
}
export function rgbToHsv([r, g, b]: RGB): RGB {
  const max = Math.max(r, g, b);
  const d = max - Math.min(r, g, b);
  return [hue(r, g, b, max, d), max === 0 ? 0 : d / max, max];
}
function hue(r: number, g: number, b: number, max: number, d: number): number {
  if (d === 0) return 0;
  const h = max === r ? ((g - b) / d) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return (h * 60 + 360) % 360;
}
const sector = (h: number, c: number, x: number): RGB => {
  const s = Math.floor((((h % 360) + 360) % 360) / 60);
  return (
    [
      [c, x, 0],
      [x, c, 0],
      [0, c, x],
      [0, x, c],
      [x, 0, c],
      [c, 0, x],
    ] as RGB[]
  )[s]!;
};
export function hslToRgb([h, s, l]: RGB): RGB {
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const x = c * (1 - Math.abs(((((h % 360) + 360) / 60) % 2) - 1));
  return sector(h, c, x).map((v) => v + l - c / 2) as RGB;
}
export function hsvToRgb([h, s, v]: RGB): RGB {
  const c = v * s;
  const x = c * (1 - Math.abs(((((h % 360) + 360) / 60) % 2) - 1));
  return sector(h, c, x).map((k) => k + v - c) as RGB;
}
export function rgbToCmyk([r, g, b]: RGB): [number, number, number, number] {
  const k = 1 - Math.max(r, g, b);
  return k === 1 ? [0, 0, 0, 1] : [(1 - r - k) / (1 - k), (1 - g - k) / (1 - k), (1 - b - k) / (1 - k), k];
}

export const toLinear = (c: number) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
export const toSrgb = (c: number) => (c <= 0.0031308 ? 12.92 * c : 1.055 * c ** (1 / 2.4) - 0.055);

export function rgbToOklab(rgb: RGB): RGB {
  const [r, g, b] = rgb.map(toLinear) as RGB;
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}
/** Linear-light result before gamut clamping, to test whether a color fits sRGB. */
export function oklabToLinear([L, a, b]: RGB): RGB {
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  return [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
}
export const oklabToRgb = (lab: RGB) => oklabToLinear(lab).map((c) => clamp(toSrgb(Math.max(0, c)))) as RGB;
export function rgbToOklch(rgb: RGB): RGB {
  const [L, a, b] = rgbToOklab(rgb);
  const C = Math.hypot(a, b);
  return [L, C, C < 1e-4 ? 0 : ((Math.atan2(b, a) * 180) / Math.PI + 360) % 360];
}
/** Reduces chroma until the color fits sRGB, keeping lightness and hue. */
export function oklchToRgb([L, C, h]: RGB): RGB {
  const at = (c: number): RGB => [L, c * Math.cos((h * Math.PI) / 180), c * Math.sin((h * Math.PI) / 180)];
  const fits = (c: number) => oklabToLinear(at(c)).every((v) => v >= -1e-4 && v <= 1 + 1e-4);
  if (fits(C)) return oklabToRgb(at(C));
  let lo = 0;
  let hi = C;
  for (let i = 0; i < 20; i++) {
    const mid = (lo + hi) / 2;
    if (fits(mid)) lo = mid;
    else hi = mid;
  }
  return oklabToRgb(at(lo));
}

export const luminance = (rgb: RGB) => {
  const [r, g, b] = rgb.map(toLinear) as RGB;
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
};
/** WCAG 2 contrast ratio, 1 to 21. */
export function contrast(a: RGB, b: RGB): number {
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}
/** Alpha compositing of `fg` over an opaque `bg`. */
export const over = (fg: RGBA, bg: RGB): RGB => [0, 1, 2].map((i) => fg[i]! * fg[3] + bg[i]! * (1 - fg[3])) as RGB;

const r1 = (v: number, d = 0) => Number(v.toFixed(d));
export function formats(c: RGBA): Record<string, string> {
  const rgb: RGB = [c[0], c[1], c[2]];
  const a = c[3] < 1 ? r1(c[3], 2) : null;
  const [h, s, l] = rgbToHsl(rgb);
  const [hv, sv, v] = rgbToHsv(rgb);
  const [L, C, H] = rgbToOklch(rgb);
  const cmyk = rgbToCmyk(rgb).map((x) => `${r1(x * 100)}%`);
  const n = rgb.map((x) => r1(x * 255));
  const sl = a === null ? "" : ` / ${a}`;
  return {
    HEX: toHex(c),
    RGB: `rgb(${n.join(" ")}${sl})`,
    HSL: `hsl(${r1(h)} ${r1(s * 100)}% ${r1(l * 100)}%${sl})`,
    HSV: `hsv(${r1(hv)}, ${r1(sv * 100)}%, ${r1(v * 100)}%)`,
    OKLCH: `oklch(${r1(L, 3)} ${r1(C, 3)} ${r1(H, 1)}${sl})`,
    CMYK: `cmyk(${cmyk.join(", ")})`,
  };
}
