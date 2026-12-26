import { useToolState } from "@/app/store";
import { t } from "@/lib/i18n";
import { Field, Select } from "@/ui";
import { Num, Split, Values } from "@/workbench/Screen";

const COMMON = ["1:1", "4:3", "3:2", "16:9", "16:10", "21:9", "9:16", "4:5", "2:3"];
const k = (s: string) => t(`design.ratio.s.${s}`);
const gcd = (a: number, b: number): number => (b ? gcd(b, a % b) : a);

export default function Ratio() {
  const [{ w, h, width, height }, set] = useToolState("design.ratio", { w: 1920, h: 1080, width: 1280, height: 720 });
  const whole = Number.isInteger(w) && Number.isInteger(h);
  const g = whole ? gcd(w, h) : 1;
  const simple = `${w / g}:${h / g}`;
  const round = (v: number) => Math.round(v * 100) / 100;
  const base = (nw: number, nh: number) => set({ w: nw, h: nh, height: round((width * nh) / nw) });
  const box = Math.min(1, 320 / ((360 * h) / w));
  return (
    <Split
      mat
      controls={
        <>
          <Field label={k("common")}>
            {({ id }) => (
              <Select
                id={id}
                value={COMMON.includes(simple) ? simple : ""}
                options={[
                  ...(COMMON.includes(simple) ? [] : [{ value: "", label: k("custom") }]),
                  ...COMMON.map((v) => ({ value: v, label: v })),
                ]}
                onChange={(v) => {
                  const [a, b] = v.split(":").map(Number);
                  if (a && b) base(a, b);
                }}
              />
            )}
          </Field>
          <span className="field-label">{k("original")}</span>
          <div className="row">
            <Num label={t("p.width")} value={w} min={0.01} max={1e6} onChange={(v) => base(v, h)} />
            <span className="faint">×</span>
            <Num label={t("p.height")} value={h} min={0.01} max={1e6} onChange={(v) => base(w, v)} />
          </div>
          <span className="field-label">{k("scaled")}</span>
          <div className="row">
            <Num
              label={t("p.width")}
              value={width}
              min={0.01}
              max={1e7}
              onChange={(v) => set({ width: v, height: round((v * h) / w) })}
            />
            <span className="faint">×</span>
            <Num
              label={t("p.height")}
              value={height}
              min={0.01}
              max={1e7}
              onChange={(v) => set({ height: v, width: round((v * w) / h) })}
            />
          </div>
          <Values
            rows={[
              { label: k("ratio"), value: simple },
              { label: k("decimal"), value: String(round((w / h) * 100) / 100) },
              { label: "CSS", value: `aspect-ratio: ${w / g} / ${h / g};` },
            ]}
          />
        </>
      }
    >
      <div className="ratio-stage">
        <div className="ratio-box mono" style={{ width: 360 * box, aspectRatio: `${w} / ${h}` }}>
          {simple}
        </div>
      </div>
    </Split>
  );
}
