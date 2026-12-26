import { Plus, Trash } from "@phosphor-icons/react";
import { useToolState } from "@/app/store";
import { parseColor } from "@/lib/color";
import { t } from "@/lib/i18n";
import { Button, Field, IconButton, Switch } from "@/ui";
import { ColorField } from "@/workbench/ParamField";
import { CodeOut, Slide, Split } from "@/workbench/Screen";

interface Layer {
  x: number;
  y: number;
  blur: number;
  spread: number;
  color: string;
  alpha: number;
  inset: boolean;
}
const k = (s: string) => t(`design.shadow.s.${s}`);
const css = (l: Layer) => {
  const c = parseColor(l.color) ?? [0, 0, 0, 1];
  const [r, g, b] = c.map((v) => Math.round(v * 255));
  return `${l.inset ? "inset " : ""}${l.x}px ${l.y}px ${l.blur}px ${l.spread}px rgb(${r} ${g} ${b} / ${l.alpha}%)`;
};

export default function Shadow() {
  const [{ layers, at, radius, box, page }, set] = useToolState("design.shadow", {
    layers: [
      { x: 0, y: 1, blur: 3, spread: 0, color: "#000000", alpha: 14, inset: false },
      { x: 0, y: 12, blur: 32, spread: -4, color: "#000000", alpha: 22, inset: false },
    ] as Layer[],
    at: 0,
    radius: 8,
    box: "#ffffff",
    page: "#e9e7e4",
  });
  const now = layers[Math.min(at, layers.length - 1)]!;
  const change = (patch: Partial<Layer>) => set({ layers: layers.map((l) => (l === now ? { ...l, ...patch } : l)) });
  const value = layers.map(css).join(",\n    ");
  return (
    <Split
      controls={
        <>
          <div className="row" style={{ gap: 4 }}>
            {layers.map((l, i) => (
              <Button key={i} small aria-pressed={l === now} onClick={() => set({ at: i })}>
                {k("layer")} {i + 1}
              </Button>
            ))}
            <IconButton
              small
              label={k("add")}
              icon={<Plus size={14} />}
              disabled={layers.length >= 6}
              onClick={() => set({ layers: [...layers, { ...now }], at: layers.length })}
            />
            <IconButton
              small
              label={k("remove")}
              icon={<Trash size={14} />}
              disabled={layers.length === 1}
              onClick={() => set({ layers: layers.filter((l) => l !== now), at: 0 })}
            />
          </div>
          <Slide label={k("x")} value={now.x} min={-100} max={100} unit="px" onChange={(x) => change({ x })} />
          <Slide label={k("y")} value={now.y} min={-100} max={100} unit="px" onChange={(y) => change({ y })} />
          <Slide label={k("blur")} value={now.blur} min={0} max={200} unit="px" onChange={(blur) => change({ blur })} />
          <Slide
            label={k("spread")}
            value={now.spread}
            min={-100}
            max={100}
            unit="px"
            onChange={(spread) => change({ spread })}
          />
          <Slide
            label={t("p.opacity")}
            value={now.alpha}
            min={0}
            max={100}
            unit="%"
            onChange={(alpha) => change({ alpha })}
          />
          <Field label={t("p.color")}>
            {({ id }) => <ColorField id={id} value={now.color} onChange={(color) => change({ color })} />}
          </Field>
          <Field label={k("inset")} inline>
            {({ id }) => <Switch checked={now.inset} labelledBy={`${id}-l`} onChange={(inset) => change({ inset })} />}
          </Field>
          <Slide label={k("radius")} value={radius} min={0} max={100} unit="px" onChange={(v) => set({ radius: v })} />
          <Field label={k("box")}>
            {({ id }) => <ColorField id={id} value={box} onChange={(v) => set({ box: v })} />}
          </Field>
          <Field label={t("p.background")}>
            {({ id }) => <ColorField id={id} value={page} onChange={(v) => set({ page: v })} />}
          </Field>
        </>
      }
    >
      <div className="preview-fill center" style={{ background: page }}>
        <div
          style={{
            width: 220,
            height: 140,
            background: box,
            borderRadius: radius,
            boxShadow: layers.map(css).join(", "),
          }}
        />
      </div>
      <CodeOut code={`box-shadow: ${value};`} />
    </Split>
  );
}
