/** Seconds from `90`, `1:30` or `00:01:30.500`, as the engine reads them. */
export function parseTime(text: string): number | null {
  const s = text.trim().replace(",", ".");
  if (!/^(\d+:){0,2}\d+(\.\d+)?$/.test(s)) return null;
  return s.split(":").reduce((total, part) => total * 60 + Number(part), 0);
}

/** The shortest text the engine reads back as the same moment, down to hundredths. */
export function showTime(seconds: number): string {
  const c = Math.max(0, Math.round(seconds * 100));
  const [h, m, s, rest] = [Math.floor(c / 360000), Math.floor(c / 6000) % 60, Math.floor(c / 100) % 60, c % 100];
  const two = (n: number) => String(n).padStart(2, "0");
  return `${h ? `${h}:${two(m)}` : m}:${two(s)}${rest ? `.${two(rest).replace(/0$/, "")}` : ""}`;
}
