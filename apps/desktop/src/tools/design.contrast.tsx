import { ArrowsLeftRight, Check, X } from "@phosphor-icons/react";
import { useToolState } from "@/app/store";
import { contrast, oklchToRgb, over, parseColor, type RGB, rgbToOklch, toHex } from "@/lib/color";
import { getLang, t } from "@/lib/i18n";
import { Button, Field } from "@/ui";
import { ColorField } from "@/workbench/ParamField";
import { Split } from "@/workbench/Screen";

const k = (s: string, a?: Record<string, string>) => t(`design.contrast.s.${s}`, a);
const RULES = [
  ["body", "AA", 4.5],
  ["large", "AA", 3],
  ["parts", "AA", 3],
  ["body", "AAA", 7],
  ["large", "AAA", 4.5],
] as const;

/** Nearest lightness of the same hue that reaches `goal`, or null when neither direction can. */
export function fix(fg: RGB, bg: RGB, goal: number): string | null {
  const [L, C, h] = rgbToOklch(fg);
  for (let d = 0.005; d <= 1; d += 0.005)
    for (const l of [L - d, L + d]) {
      if (l < 0 || l > 1) continue;
      const hex = toHex(oklchToRgb([l, C, h]));
      const p = parseColor(hex)!;
      if (contrast([p[0], p[1], p[2]], bg) >= goal) return hex;
    }
  return null;
}

export default function Contrast() {
  const [{ fg, bg }, set] = useToolState("design.contrast", { fg: "#6b6b6b", bg: "#f4f1ee" });
  const back = parseColor(bg) ?? [1, 1, 1, 1];
  const b = over(back, [1, 1, 1]);
  const f = over(parseColor(fg) ?? [0, 0, 0, 1], b);
  const ratio = contrast(f, b);
  // Never round up into a pass: 4.499 is not 4.5.
  const shown = (Math.floor(ratio * 100) / 100).toLocaleString(getLang(), { minimumFractionDigits: 2 });
  const better = ratio < 4.5 ? fix(f, b, 4.5) : null;
  return (
    <Split
      controls={
        <>
          <Field label={k("text")}>
            {({ id }) => <ColorField id={id} value={fg} onChange={(v) => set({ fg: v })} />}
          </Field>
          <Field label={t("p.background")}>
            {({ id }) => <ColorField id={id} value={bg} onChange={(v) => set({ bg: v })} />}
          </Field>
          <Button icon={<ArrowsLeftRight size={15} />} onClick={() => set({ fg: bg, bg: fg })}>
            {k("swap")}
          </Button>
          {better && <Button onClick={() => set({ fg: better })}>{k("use", { color: better })}</Button>}
        </>
      }
    >
      <div className="contrast-sample" style={{ background: toHex(b), color: toHex(f) }}>
        <p style={{ fontSize: 24, lineHeight: "32px", fontWeight: 650 }}>{k("sample_large")}</p>
        <p style={{ fontSize: 14, lineHeight: "21px" }}>{k("sample")}</p>
      </div>
      <p className="ratio-big">
        <span className="mono">{shown}</span> <span className="dim">: 1</span>
      </p>
      <ul className="checks">
        {RULES.map(([what, level, min]) => {
          const ok = ratio >= min;
          return (
            <li key={what + level}>
              {ok ? <Check size={16} color="var(--ok)" /> : <X size={16} color="var(--err)" />}
              <span className="grow">
                {k(what)} <span className="faint">{level}</span>
              </span>
              <span className="num faint">{min.toLocaleString(getLang())}</span>
              <span className={ok ? "" : "err-text"}>{k(ok ? "pass" : "fail")}</span>
            </li>
          );
        })}
      </ul>
    </Split>
  );
}
