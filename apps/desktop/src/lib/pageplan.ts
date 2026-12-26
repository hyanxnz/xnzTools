/** The page list of `pdf.organize`, as pages and as the text the engine reads: `3, 1@90, 2-4, blank`. */
export interface PlanItem {
  /** From 0; null is a blank page. */
  page: number | null;
  turn: number;
}

export const identity = (count: number): PlanItem[] => Array.from({ length: count }, (_, page) => ({ page, turn: 0 }));

/** Null when the text isn't a valid plan for a document of `count` pages. */
export function parsePlan(text: string, count: number): PlanItem[] | null {
  const out: PlanItem[] = [];
  for (const raw of text.split(",")) {
    const item = raw.trim();
    if (!item) continue;
    if (/^blank$/i.test(item)) {
      out.push({ page: null, turn: 0 });
      continue;
    }
    const m = /^(\d+)(?:\s*-\s*(\d+))?(?:\s*@\s*(\d+))?$/.exec(item);
    if (!m) return null;
    const from = Number(m[1]);
    const to = Number(m[2] ?? m[1]);
    const turn = Number(m[3] ?? 0);
    if (from < 1 || to < 1 || from > count || to > count || turn % 90) return null;
    const step = from <= to ? 1 : -1;
    for (let p = from; p !== to + step; p += step) out.push({ page: p - 1, turn: turn % 360 });
  }
  return out;
}

export function writePlan(items: PlanItem[]): string {
  const out: string[] = [];
  for (let i = 0; i < items.length; i++) {
    const it = items[i]!;
    if (it.page === null) {
      out.push("blank");
      continue;
    }
    let j = i;
    while (items[j + 1]?.page === it.page + (j + 1 - i) && items[j + 1]?.turn === it.turn) j++;
    out.push((j > i ? `${it.page + 1}-${it.page + 1 + j - i}` : `${it.page + 1}`) + (it.turn ? `@${it.turn}` : ""));
    i = j;
  }
  return out.join(", ");
}

/** Moves the selected items, keeping their order, to just before position `to`. */
export function movePages<T>(items: T[], picked: Set<number>, to: number): T[] {
  const moving = items.filter((_, i) => picked.has(i));
  const before = items.filter((_, i) => i < to && !picked.has(i));
  const after = items.filter((_, i) => i >= to && !picked.has(i));
  return [...before, ...moving, ...after];
}
