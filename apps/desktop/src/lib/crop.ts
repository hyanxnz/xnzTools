export interface Area {
  x: number;
  y: number;
  w: number;
  h: number;
}
export type Grip = "move" | "n" | "s" | "e" | "w" | "ne" | "nw" | "se" | "sw";

/** Same arithmetic as the engine: the largest area of a ratio, anchored at one of nine positions. */
export function ratioArea(W: number, H: number, ratio: string, position: string): Area {
  const [a = 1, b = 1] = ratio.split(":").map(Number);
  const wide = W * b > H * a;
  const w = Math.max(1, wide ? Math.round((H * a) / b) : W);
  const h = Math.max(1, wide ? H : Math.round((W * b) / a));
  const at = (free: number, start: string, end: string) =>
    position.includes(start) ? 0 : position.includes(end) ? free : Math.floor(free / 2);
  return { x: at(W - w, "left", "right"), y: at(H - h, "top", "bottom"), w, h };
}

/** Moves or resizes `from` by a pointer delta, staying inside the image. `ratio` (w/h) keeps proportions. */
export function dragArea(from: Area, grip: Grip, dx: number, dy: number, W: number, H: number, ratio?: number): Area {
  const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
  if (grip === "move")
    return {
      ...from,
      x: Math.round(clamp(from.x + dx, 0, W - from.w)),
      y: Math.round(clamp(from.y + dy, 0, H - from.h)),
    };
  let [l, t, r, b] = [from.x, from.y, from.x + from.w, from.y + from.h];
  if (grip.includes("w")) l = clamp(l + dx, 0, r - 1);
  if (grip.includes("e")) r = clamp(r + dx, l + 1, W);
  if (grip.includes("n")) t = clamp(t + dy, 0, b - 1);
  if (grip.includes("s")) b = clamp(b + dy, t + 1, H);
  if (ratio) {
    // The side being dragged leads; the other follows and both shrink together at an edge.
    const byHeight = grip === "n" || grip === "s";
    let w = byHeight ? (b - t) * ratio : r - l;
    const roomX = grip.includes("w") ? r : W - l;
    const roomY = grip.includes("n") ? b : H - t;
    w = Math.min(w, roomX, roomY * ratio);
    const h = w / ratio;
    if (grip.includes("w")) l = r - w;
    else r = l + w;
    if (grip.includes("n")) t = b - h;
    else b = t + h;
  }
  const x = Math.round(l);
  const y = Math.round(t);
  return { x, y, w: Math.max(1, Math.round(r) - x), h: Math.max(1, Math.round(b) - y) };
}
