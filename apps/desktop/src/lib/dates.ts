/** Calendar math on plain dates, always in UTC so daylight saving never adds or removes a day. */
const DAY = 86_400_000;

export const parseDay = (s: string): Date | null => {
  const m = /^(\d{4})-(\d\d)-(\d\d)$/.exec(s);
  if (!m) return null;
  const d = new Date(Date.UTC(+m[1]!, +m[2]! - 1, +m[3]!));
  return d.getUTCMonth() === +m[2]! - 1 ? d : null;
};
export const isoDay = (d: Date) => d.toISOString().slice(0, 10);
export const today = () => {
  const n = new Date();
  return isoDay(new Date(Date.UTC(n.getFullYear(), n.getMonth(), n.getDate())));
};
export const daysBetween = (a: Date, b: Date) => Math.round((b.getTime() - a.getTime()) / DAY);
export const addDays = (d: Date, n: number) => new Date(d.getTime() + n * DAY);

/** Jan 31 plus one month is the last day of February, not March 3. */
export function addMonths(d: Date, n: number): Date {
  const first = new Date(Date.UTC(d.getUTCFullYear(), d.getUTCMonth() + n, 1));
  const last = new Date(Date.UTC(first.getUTCFullYear(), first.getUTCMonth() + 1, 0)).getUTCDate();
  first.setUTCDate(Math.min(d.getUTCDate(), last));
  return first;
}

export function parts(from: Date, to: Date): { years: number; months: number; days: number } {
  const [a, b] = from <= to ? [from, to] : [to, from];
  let months = (b.getUTCFullYear() - a.getUTCFullYear()) * 12 + b.getUTCMonth() - a.getUTCMonth();
  if (addMonths(a, months) > b) months--;
  return { years: Math.floor(months / 12), months: months % 12, days: daysBetween(addMonths(a, months), b) };
}

const isWork = (d: Date) => d.getUTCDay() !== 0 && d.getUTCDay() !== 6;
/** Monday to Friday, counting the end but not the start. */
export function workdaysBetween(a: Date, b: Date): number {
  if (a > b) return -workdaysBetween(b, a);
  const total = daysBetween(a, b);
  const weeks = Math.floor(total / 7);
  let n = weeks * 5;
  for (let i = weeks * 7 + 1; i <= total; i++) if (isWork(addDays(a, i))) n++;
  return n;
}
export function addWorkdays(d: Date, n: number): Date {
  const step = Math.sign(n);
  let left = Math.abs(n);
  const weeks = isWork(d) ? Math.floor(left / 5) : 0;
  let out = addDays(d, weeks * 7 * step);
  left -= weeks * 5;
  while (left > 0) {
    out = addDays(out, step);
    if (isWork(out)) left--;
  }
  return out;
}

/** Minutes east of UTC in a zone at a moment. */
export function offsetAt(zone: string, at: number): number {
  const f = new Intl.DateTimeFormat("en-US", {
    timeZone: zone,
    hourCycle: "h23",
    year: "numeric",
    month: "numeric",
    day: "numeric",
    hour: "numeric",
    minute: "numeric",
    second: "numeric",
  });
  const p = Object.fromEntries(f.formatToParts(at).map((x) => [x.type, Number(x.value)]));
  return Math.round(
    (Date.UTC(p.year!, p.month! - 1, p.day!, p.hour!, p.minute!, p.second!) - Math.floor(at / 1000) * 1000) / 60_000,
  );
}
/** Moment at which clocks in `zone` show `YYYY-MM-DDTHH:MM`. */
export function momentIn(zone: string, local: string): number | null {
  const m = /^(\d{4})-(\d\d)-(\d\d)T(\d\d):(\d\d)/.exec(local);
  if (!m) return null;
  const wall = Date.UTC(+m[1]!, +m[2]! - 1, +m[3]!, +m[4]!, +m[5]!);
  // The offset depends on the answer; a second pass settles the days when clocks change.
  const guess = wall - offsetAt(zone, wall) * 60_000;
  return wall - offsetAt(zone, guess) * 60_000;
}
