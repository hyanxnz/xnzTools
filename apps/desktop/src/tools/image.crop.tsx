import { useEffect, useRef, useState } from "react";
import { type Area, dragArea, type Grip, ratioArea } from "@/lib/crop";
import { t } from "@/lib/i18n";
import { thumbUrl } from "@/lib/ipc";
import type { ToolSpec } from "@/lib/types";
import { FileBench, type StageProps } from "@/workbench/FileBench";

const GRIPS: Grip[] = ["nw", "n", "ne", "e", "se", "s", "sw", "w"];

/** The frame is the control: dragging it writes the same options the panel shows. */
function CropStage({ file, probe, params, onParams }: StageProps) {
  const box = useRef<HTMLDivElement>(null);
  const [view, setView] = useState({ w: 0, h: 0 });
  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const o = new ResizeObserver(() => setView({ w: el.clientWidth, h: el.clientHeight }));
    o.observe(el);
    return () => o.disconnect();
  }, []);
  const W = probe?.width ?? 0;
  const H = probe?.height ?? 0;
  if (!W || !H) return <div ref={box} className="mat crop-stage" />;
  const scale = Math.min((view.w - 56) / W, (view.h - 56) / H, 4) || 1;
  const n = (key: string) => Number(params[key] ?? 0);
  const x = Math.min(n("x"), W - 1);
  const y = Math.min(n("y"), H - 1);
  const area: Area =
    params.mode === "area"
      ? { x, y, w: Math.min(n("width") || W, W - x), h: Math.min(n("height") || H, H - y) }
      : ratioArea(W, H, String(params.ratio), String(params.position));
  const put = (a: Area) => onParams({ mode: "area", x: a.x, y: a.y, width: a.w, height: a.h });

  const drag = (grip: Grip) => (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    const from = { px: e.clientX, py: e.clientY, area };
    const locked = params.mode === "ratio";
    const move = (ev: Event) => {
      const m = ev as PointerEvent;
      put(
        dragArea(
          from.area,
          grip,
          (m.clientX - from.px) / scale,
          (m.clientY - from.py) / scale,
          W,
          H,
          locked || m.shiftKey ? from.area.w / from.area.h : undefined,
        ),
      );
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("lostpointercapture", () => el.removeEventListener("pointermove", move), { once: true });
  };
  const keys = (e: React.KeyboardEvent) => {
    const d = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (!d) return;
    e.preventDefault();
    const by = e.shiftKey ? 10 : 1;
    // Alt changes the size, plain arrows move.
    put(dragArea(area, e.altKey ? "se" : "move", d[0]! * by, d[1]! * by, W, H));
  };
  return (
    <div ref={box} className="mat crop-stage">
      <div className="crop-image" style={{ width: W * scale, height: H * scale }}>
        <img src={thumbUrl(file.path, 1600)} alt={file.name} draggable={false} />
        <div
          className="crop-frame"
          // biome-ignore lint/a11y/noNoninteractiveTabindex: the frame is moved with the arrow keys
          tabIndex={0}
          role="application"
          aria-label={`${t("image.crop.s.frame")} ${area.w} × ${area.h}`}
          style={{ left: area.x * scale, top: area.y * scale, width: area.w * scale, height: area.h * scale }}
          onPointerDown={drag("move")}
          onKeyDown={keys}
        >
          {GRIPS.map((g) => (
            <i key={g} data-grip={g} onPointerDown={drag(g)} />
          ))}
        </div>
      </div>
      <div className="mat-info num">
        <strong>
          {area.w}×{area.h}
        </strong>
        <span className="faint">
          {W}×{H}
        </span>
      </div>
    </div>
  );
}

export default ({ spec }: { spec: ToolSpec }) => <FileBench spec={spec} Stage={CropStage} />;
