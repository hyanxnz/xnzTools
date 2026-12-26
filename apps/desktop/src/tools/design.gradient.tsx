import { Plus, Trash } from "@phosphor-icons/react";
import { useToolState } from "@/app/store";
import { t } from "@/lib/i18n";
import { Button, IconButton, Segmented } from "@/ui";
import { ColorField } from "@/workbench/ParamField";
import { CodeOut, Num, Slide, Split } from "@/workbench/Screen";

interface Stop {
  color: string;
  at: number;
}
const k = (s: string) => t(`design.gradient.s.${s}`);

export default function Gradient() {
  const [{ type, angle, space, stops }, set] = useToolState("design.gradient", {
    type: "linear",
    angle: 90,
    space: "oklch",
    stops: [
      { color: "#ff7a1a", at: 0 },
      { color: "#7a1fff", at: 100 },
    ] as Stop[],
  });
  const list = [...stops]
    .sort((a, b) => a.at - b.at)
    .map((s) => `${s.color} ${s.at}%`)
    .join(", ");
  const mix = space === "srgb" ? "" : `in ${space}`;
  const shape = type === "linear" ? `${angle}deg` : type === "conic" ? `from ${angle}deg` : "circle";
  const css = `${type}-gradient(${[shape, mix].filter(Boolean).join(" ")}, ${list})`;
  const change = (i: number, patch: Partial<Stop>) =>
    set({ stops: stops.map((s, j) => (j === i ? { ...s, ...patch } : s)) });
  return (
    <Split
      controls={
        <>
          <Segmented
            label={k("type")}
            value={type}
            onChange={(v) => set({ type: v })}
            options={["linear", "radial", "conic"].map((v) => ({ value: v, label: k(v) }))}
          />
          {type !== "radial" && (
            <Slide label={t("p.angle")} value={angle} min={0} max={360} unit="°" onChange={(v) => set({ angle: v })} />
          )}
          <span className="field-label">{k("colors")}</span>
          {stops.map((s, i) => (
            <div key={i} className="row" style={{ gap: 6 }}>
              <div className="grow">
                <ColorField value={s.color} onChange={(color) => change(i, { color })} />
              </div>
              <div className="unit-box" data-unit="%">
                <Num
                  label={k("position")}
                  width={64}
                  min={0}
                  max={100}
                  value={s.at}
                  onChange={(at) => change(i, { at })}
                />
              </div>
              <IconButton
                small
                label={k("remove")}
                icon={<Trash size={14} />}
                disabled={stops.length <= 2}
                onClick={() => set({ stops: stops.filter((_, j) => j !== i) })}
              />
            </div>
          ))}
          <Button
            small
            icon={<Plus size={14} />}
            disabled={stops.length >= 10}
            onClick={() =>
              set({
                stops: [...stops, { color: stops.at(-1)!.color, at: Math.min(100, (stops.at(-1)?.at ?? 0) + 10) }],
              })
            }
          >
            {k("add")}
          </Button>
          <span className="field-label">{k("mix")}</span>
          <Segmented
            label={k("mix")}
            value={space}
            onChange={(v) => set({ space: v })}
            options={[
              { value: "oklch", label: k("vivid") },
              { value: "oklab", label: k("smooth") },
              { value: "srgb", label: k("classic") },
            ]}
          />
        </>
      }
    >
      <div className="preview-fill" style={{ background: css }} role="img" aria-label={css} />
      <CodeOut code={`background: ${css};`} />
    </Split>
  );
}
