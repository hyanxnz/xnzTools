import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { bytes, percent } from "@/lib/format";
import { t } from "@/lib/i18n";
import type { Probe } from "@/lib/types";
import { Segmented } from "@/ui";

interface Side {
  url: string;
  width: number;
  height: number;
  size: number;
}

const RULER = 18;
const STEPS = [1, 2, 5, 10, 20, 50, 100, 200, 500, 1000, 2000, 5000, 10000];

/** Ruler along one edge of the mat, in the image's own pixels. */
function Ruler({
  axis,
  origin,
  scale,
  length,
  size,
}: {
  axis: "x" | "y";
  origin: number;
  scale: number;
  length: number;
  size: number;
}) {
  const ref = useRef<HTMLCanvasElement>(null);
  useLayoutEffect(() => {
    const c = ref.current;
    if (!c || length <= 0) return;
    const dpr = devicePixelRatio;
    const [w, h] = axis === "x" ? [length, RULER] : [RULER, length];
    c.width = w * dpr;
    c.height = h * dpr;
    const g = c.getContext("2d");
    if (!g) return;
    const css = getComputedStyle(c);
    g.scale(dpr, dpr);
    g.font = "9px 'Commit Mono'";
    g.fillStyle = css.color;
    g.strokeStyle = css.borderColor;
    g.lineWidth = 1;
    const step = STEPS.find((s) => s * scale >= 56) ?? 20000;
    const minor = step / 5;
    // Orange marks the extent of the image itself.
    g.fillStyle = css.outlineColor;
    if (axis === "x") g.fillRect(origin, RULER - 2, size * scale, 2);
    else g.fillRect(RULER - 2, origin, 2, size * scale);
    g.fillStyle = css.color;
    for (let v = Math.ceil(-origin / scale / minor) * minor; v * scale + origin < length; v += minor) {
      const p = Math.round(v * scale + origin) + 0.5;
      const major = Math.abs(v % step) < 1e-6;
      g.beginPath();
      if (axis === "x") {
        g.moveTo(p, RULER);
        g.lineTo(p, major ? 6 : RULER - 4);
      } else {
        g.moveTo(RULER, p);
        g.lineTo(major ? 6 : RULER - 4, p);
      }
      g.stroke();
      if (!major) continue;
      if (axis === "x") g.fillText(String(Math.round(v)), p + 3, 9);
      else {
        g.save();
        g.translate(9, p - 3);
        g.rotate(-Math.PI / 2);
        g.fillText(String(Math.round(v)), 0, 0);
        g.restore();
      }
    }
  });
  return <canvas ref={ref} className={`ruler ${axis}`} aria-hidden />;
}

/** The cutting mat with something on it: pan, zoom, and a before/after blade when both sides line up. */
export function MatPreview({ before, after, busy }: { before: Side | null; after?: Side | null; busy?: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ w: 0, h: 0 });
  const [cam, setCam] = useState<{ scale: number; x: number; y: number } | null>(null);
  const [cut, setCut] = useState(0.5);
  const [side, setSide] = useState<"before" | "after">("after");
  const main = after ?? before;
  const lined =
    !!before &&
    !!after &&
    Math.abs(before.width / before.height - after.width / after.height) < 0.015 * (after.width / after.height);

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setView({ w: el.clientWidth - RULER, h: el.clientHeight - RULER }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const shownSide = !after || (!lined && side === "before" && before) ? before : after;
  const W = shownSide?.width || 1;
  const H = shownSide?.height || 1;
  // biome-ignore lint/correctness/useExhaustiveDependencies: a different picture starts fitted again
  useEffect(() => setCam(null), [before?.url, W, H]);

  const fit = Math.min((view.w - 48) / W, (view.h - 48) / H, 1) || 1;
  const scale = cam?.scale ?? fit;
  const x = cam?.x ?? (view.w - W * fit) / 2;
  const y = cam?.y ?? (view.h - H * fit) / 2;

  const zoomAt = useCallback(
    (cx: number, cy: number, factor: number) => {
      const next = Math.min(16, Math.max(fit / 4, scale * factor));
      setCam({ scale: next, x: cx - ((cx - x) * next) / scale, y: cy - ((cy - y) * next) / scale });
    },
    [scale, x, y, fit],
  );
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const wheel = (e: WheelEvent) => {
      e.preventDefault();
      const r = el.getBoundingClientRect();
      zoomAt(e.clientX - r.left - RULER, e.clientY - r.top - RULER, Math.exp(-e.deltaY * 0.0015));
    };
    el.addEventListener("wheel", wheel, { passive: false });
    return () => el.removeEventListener("wheel", wheel);
  }, [zoomAt]);

  const pan = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    const el = e.currentTarget;
    el.setPointerCapture(e.pointerId);
    const from = { px: e.clientX, py: e.clientY, x, y };
    const move = (m: PointerEvent) =>
      setCam({ scale, x: from.x + m.clientX - from.px, y: from.y + m.clientY - from.py });
    el.addEventListener("pointermove", move as EventListener);
    el.addEventListener("lostpointercapture", () => el.removeEventListener("pointermove", move as EventListener), {
      once: true,
    });
  };
  const drag = (e: React.PointerEvent) => {
    e.stopPropagation();
    const el = e.currentTarget;
    const r = box.current?.getBoundingClientRect();
    if (!r) return;
    el.setPointerCapture(e.pointerId);
    const move = (m: PointerEvent) => setCut(Math.min(1, Math.max(0, (m.clientX - r.left - RULER - x) / (W * scale))));
    el.addEventListener("pointermove", move as EventListener);
    el.addEventListener("lostpointercapture", () => el.removeEventListener("pointermove", move as EventListener), {
      once: true,
    });
  };

  const style = { width: W * scale, height: H * scale, transform: `translate(${x}px, ${y}px)` };
  const pixelated = scale >= 3 ? "pixelated" : undefined;
  const saved = before && after ? 1 - after.size / Math.max(1, before.size) : 0;
  return (
    <div className="mat-view" ref={box}>
      <Ruler axis="x" origin={x} scale={scale} length={view.w} size={W} />
      <Ruler axis="y" origin={y} scale={scale} length={view.h} size={H} />
      {/* biome-ignore lint/a11y/noStaticElementInteractions: panning; the buttons and keys zoom too */}
      <div
        className="mat stage"
        onPointerDown={pan}
        onDoubleClick={() => setCam(cam ? null : { scale: 1, x: (view.w - W) / 2, y: (view.h - H) / 2 })}
      >
        {main && view.w > 0 && (
          <>
            {lined && before && after ? (
              <>
                <img
                  src={before.url}
                  alt={t("ui.before")}
                  style={{ ...style, imageRendering: pixelated }}
                  draggable={false}
                />
                <img
                  src={after.url}
                  alt={t("ui.after")}
                  style={{ ...style, clipPath: `inset(0 0 0 ${cut * 100}%)`, imageRendering: pixelated }}
                  draggable={false}
                />
                <div
                  className="blade"
                  role="slider"
                  tabIndex={0}
                  aria-label={t("ui.compare_slider")}
                  aria-valuenow={Math.round(cut * 100)}
                  aria-valuemin={0}
                  aria-valuemax={100}
                  style={{ transform: `translate(${x + cut * W * scale}px, 0)` }}
                  onPointerDown={drag}
                  onKeyDown={(e) => {
                    const d = { ArrowLeft: -0.02, ArrowRight: 0.02 }[e.key];
                    if (d) setCut((c) => Math.min(1, Math.max(0, c + d)));
                  }}
                />
              </>
            ) : (
              shownSide && (
                <img src={shownSide.url} alt="" style={{ ...style, imageRendering: pixelated }} draggable={false} />
              )
            )}
          </>
        )}
      </div>
      <div className="mat-info num">
        {busy && <span className="spinner" role="status" aria-label={t("ui.working")} />}
        {before && <span>{bytes(before.size)}</span>}
        {before && after && (
          <>
            <span className="faint">→</span>
            <strong>{bytes(after.size)}</strong>
            {Math.abs(saved) >= 0.005 && <span className={saved > 0 ? "saved" : "faint"}>{percent(-saved)}</span>}
          </>
        )}
        {main && (
          <span className="faint">
            {before && after && (before.width !== after.width || before.height !== after.height)
              ? `${before.width}×${before.height} → `
              : ""}
            {main.width}×{main.height}
          </span>
        )}
        <span className="faint">{percent(scale)}</span>
      </div>
      {!lined && before && after && (
        <div className="mat-toggle">
          <Segmented
            label={t("ui.compare")}
            value={side}
            onChange={setSide}
            options={[
              { value: "before", label: t("ui.before") },
              { value: "after", label: t("ui.after") },
            ]}
          />
        </div>
      )}
    </div>
  );
}

export const sideOf = (url: string, size: number, p?: Probe): Side | null =>
  p?.width && p.height ? { url, size, width: p.width, height: p.height } : null;
