import { getLang } from "./i18n";

const num = (v: number, digits: number) =>
  v.toLocaleString(getLang(), { minimumFractionDigits: digits, maximumFractionDigits: digits });

/** Decimal units, matching how upload limits are written and how the engine counts them. */
export function bytes(n: number): string {
  if (n < 1000) return `${n} B`;
  const units = ["kB", "MB", "GB", "TB"];
  let v = n / 1000;
  let i = 0;
  // Compare after rounding so 999,950 becomes "1.0 MB" and not "1,000 kB".
  while (i < units.length - 1 && Math.round(v) >= 1000) {
    v /= 1000;
    i++;
  }
  return `${num(v, v < 10 ? 2 : v < 100 ? 1 : 0)} ${units[i]}`;
}

export function percent(ratio: number): string {
  const p = ratio * 100;
  return `${num(p, Math.abs(p) < 10 && p % 1 !== 0 ? 1 : 0)}%`;
}

export function duration(ms: number): string {
  if (ms < 1000) return `${Math.round(ms)} ms`;
  const s = ms / 1000;
  if (s < 60) return `${num(s, 1)} s`;
  const m = Math.floor(s / 60);
  return m < 60 ? `${m} min ${Math.round(s % 60)} s` : `${Math.floor(m / 60)} h ${m % 60} min`;
}

export function clock(seconds: number): string {
  const s = Math.floor(seconds);
  const mm = String(Math.floor(s / 60) % 60).padStart(s >= 3600 ? 2 : 1, "0");
  const ss = String(s % 60).padStart(2, "0");
  return s >= 3600 ? `${Math.floor(s / 3600)}:${mm}:${ss}` : `${mm}:${ss}`;
}

export function parseSize(text: string): number | null {
  const m = /^\s*([\d.,]+)\s*(b|k|kb|m|mb|g|gb|kib|mib|gib)?\s*$/i.exec(text);
  if (!m?.[1]) return null;
  const n = Number(m[1].replace(",", "."));
  const u = (m[2] ?? "b").toLowerCase();
  const mult: Record<string, number> = {
    b: 1,
    k: 1e3,
    kb: 1e3,
    m: 1e6,
    mb: 1e6,
    g: 1e9,
    gb: 1e9,
    kib: 1024,
    mib: 1024 ** 2,
    gib: 1024 ** 3,
  };
  return Number.isFinite(n) ? Math.round(n * (mult[u] ?? 1)) : null;
}

export const relTime = (at: number): string => {
  const f = new Intl.RelativeTimeFormat(getLang(), { numeric: "auto" });
  const s = (at - Date.now()) / 1000;
  const steps: [number, Intl.RelativeTimeFormatUnit][] = [
    [60, "second"],
    [3600, "minute"],
    [86400, "hour"],
    [2592000, "day"],
    [31536000, "month"],
  ];
  let div = 1;
  for (const [limit, unit] of steps) {
    if (Math.abs(s) < limit) return f.format(Math.round(s / div), unit);
    div = limit;
  }
  return f.format(Math.round(s / 31536000), "year");
};
