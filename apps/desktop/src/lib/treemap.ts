export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Squarified treemap (Bruls, Huizing, van Wijk): keeps boxes close to squares, largest first. */
export function treemap(sizes: number[], area: Box): Box[] {
  const total = sizes.reduce((n, s) => n + s, 0);
  if (total <= 0 || area.w <= 0 || area.h <= 0) return sizes.map(() => ({ x: area.x, y: area.y, w: 0, h: 0 }));
  const scale = (area.w * area.h) / total;
  const out: Box[] = [];
  let { x, y, w, h } = area;
  let i = 0;
  const worst = (row: number[], sum: number, side: number) => {
    const s2 = sum * sum;
    return Math.max((side * side * Math.max(...row)) / s2, s2 / (side * side * Math.max(1e-9, Math.min(...row))));
  };
  while (i < sizes.length) {
    const side = Math.min(w, h);
    const row: number[] = [];
    let sum = 0;
    while (i + row.length < sizes.length) {
      const next = sizes[i + row.length]! * scale;
      if (row.length && worst([...row, next], sum + next, side) > worst(row, sum, side)) break;
      row.push(next);
      sum += next;
    }
    const thick = side > 0 ? sum / side : 0;
    let at = 0;
    for (const a of row) {
      const len = thick > 0 ? a / thick : 0;
      out.push(w >= h ? { x, y: y + at, w: thick, h: len } : { x: x + at, y, w: len, h: thick });
      at += len;
    }
    if (w >= h) {
      x += thick;
      w -= thick;
    } else {
      y += thick;
      h -= thick;
    }
    i += row.length;
  }
  return out;
}
