import { toast, useToolState } from "@/app/store";
import { contrast, oklchToRgb, parseColor, type RGB, rgbToOklch, toHex } from "@/lib/color";
import { t } from "@/lib/i18n";
import { ipc } from "@/lib/ipc";
import { Field, Segmented } from "@/ui";
import { ColorField } from "@/workbench/ParamField";
import { CodeOut, Split } from "@/workbench/Screen";

const STEPS = [50, 100, 200, 300, 400, 500, 600, 700, 800, 900, 950];
const LIGHT = [0.975, 0.945, 0.89, 0.815, 0.735, 0.655, 0.57, 0.485, 0.405, 0.335, 0.255];
const TURNS: Record<string, number[]> = {
  complement: [0, 180],
  analogous: [-30, 0, 30],
  triad: [0, 120, 240],
  split: [0, 150, 210],
  square: [0, 90, 180, 270],
};
const k = (s: string) => t(`design.palette.s.${s}`);

/** Eleven steps of one hue. The step closest in lightness is the color itself, untouched. */
function shades(rgb: RGB): string[] {
  const [L, C, h] = rgbToOklch(rgb);
  const at = LIGHT.reduce((best, l, i) => (Math.abs(l - L) < Math.abs(LIGHT[best]! - L) ? i : best), 0);
  return LIGHT.map((l, i) => {
    if (i === at) return toHex(rgb);
    // Very light and very dark steps can't carry the full chroma without looking dirty.
    const room = Math.min(1, (l < L ? l / L : (1 - l) / Math.max(1e-6, 1 - L)) + 0.12);
    return toHex(oklchToRgb([l, C * room, h]));
  });
}

function Swatches({ colors, labels }: { colors: string[]; labels?: (string | number)[] }) {
  return (
    <div className="swatches">
      {colors.map((c, i) => {
        const p = parseColor(c)!;
        const rgb: RGB = [p[0], p[1], p[2]];
        return (
          <button
            key={`${c}${i}`}
            type="button"
            style={{ background: c, color: contrast(rgb, [1, 1, 1]) > contrast(rgb, [0, 0, 0]) ? "#fff" : "#000" }}
            aria-label={`${t("ui.copy")} ${c}`}
            onClick={() => ipc.copyText(c).then(() => toast(t("ui.copied_value", { value: c })))}
          >
            {labels && <span>{labels[i]}</span>}
            <span className="mono">{c}</span>
          </button>
        );
      })}
    </div>
  );
}

export default function Palette() {
  const [{ color, name, as }, set] = useToolState("design.palette", { color: "#ff7a1a", name: "brand", as: "css" });
  const p = parseColor(color) ?? [0, 0, 0, 1];
  const rgb: RGB = [p[0], p[1], p[2]];
  const scale = shades(rgb);
  const [L, C, h] = rgbToOklch(rgb);
  const id =
    name
      .trim()
      .toLowerCase()
      .replace(/[^a-z\d]+/g, "-") || "brand";
  const code =
    as === "css"
      ? `:root {\n${scale.map((c, i) => `  --${id}-${STEPS[i]}: ${c};`).join("\n")}\n}`
      : as === "tailwind"
        ? `@theme {\n${scale.map((c, i) => `  --color-${id}-${STEPS[i]}: ${c};`).join("\n")}\n}`
        : JSON.stringify({ [id]: Object.fromEntries(scale.map((c, i) => [STEPS[i], c])) }, null, 2);
  return (
    <Split
      controls={
        <>
          <Field label={k("base")}>
            {({ id }) => <ColorField id={id} value={color} onChange={(v) => set({ color: v })} />}
          </Field>
          <Field label={t("ui.name")}>
            {({ id }) => (
              <input
                id={id}
                className="input"
                value={name}
                maxLength={40}
                onChange={(e) => set({ name: e.target.value })}
              />
            )}
          </Field>
          <Segmented
            label={k("format")}
            value={as}
            onChange={(v) => set({ as: v })}
            options={[
              { value: "css", label: "CSS" },
              { value: "tailwind", label: "Tailwind" },
              { value: "json", label: "JSON" },
            ]}
          />
          <CodeOut code={code} />
        </>
      }
    >
      <h3>{k("shades")}</h3>
      <Swatches colors={scale} labels={STEPS} />
      {Object.entries(TURNS).map(([key, turns]) => (
        <section key={key} style={{ marginTop: 18 }}>
          <h3>{k(key)}</h3>
          <Swatches
            colors={turns.map((a) => (a === 0 ? toHex(rgb) : toHex(oklchToRgb([L, C, (h + a + 360) % 360]))))}
          />
        </section>
      ))}
    </Split>
  );
}
