import type { ReactNode } from "react";
import { useToolState } from "@/app/store";
import { tidy } from "@/lib/calc";
import { getLang, t } from "@/lib/i18n";
import { CopyButton } from "@/ui";
import { Num } from "@/workbench/Screen";

/** Sentences with holes, because "which box is the base?" is what people get wrong. */
export default function Percent() {
  const [s, set] = useToolState("general.percent", {
    a: [15, 200],
    b: [30, 200],
    c: [200, 250],
    d: [200, 10],
    e: [180, 10],
  });
  type Key = keyof typeof s;
  const show = (v: number, sign = false) =>
    Number.isFinite(v)
      ? tidy(v).toLocaleString(getLang(), { maximumFractionDigits: 4, signDisplay: sign ? "exceptZero" : "auto" })
      : "–";
  const rows: { key: Key; result: number; percent?: boolean; sign?: boolean }[] = [
    { key: "a", result: (s.a[0]! / 100) * s.a[1]! },
    { key: "b", result: (s.b[0]! / s.b[1]!) * 100, percent: true },
    { key: "c", result: ((s.c[1]! - s.c[0]!) / Math.abs(s.c[0]!)) * 100, percent: true, sign: true },
    { key: "d", result: s.d[0]! * (1 + s.d[1]! / 100) },
    { key: "e", result: s.e[0]! / (1 - s.e[1]! / 100) },
  ];
  return (
    <ul className="sentences scroll">
      {rows.map(({ key, result, percent, sign }) => {
        const text = t(`general.percent.s.${key}`);
        const value = `${show(result, sign)}${percent ? "%" : ""}`;
        const parts: ReactNode[] = text.split(/(\{[01]\})/).map((p, i) => {
          const hole = /^\{([01])\}$/.exec(p)?.[1];
          if (!hole) return p;
          const at = Number(hole);
          return (
            <Num
              key={i}
              width={92}
              label={`${text} (${at + 1})`}
              value={s[key][at]!}
              onChange={(v) => set({ [key]: s[key].map((x, k) => (k === at ? v : x)) })}
            />
          );
        });
        return (
          <li key={key}>
            <span className="sentence">{parts}</span>
            <strong className="mono selectable">{value}</strong>
            <CopyButton text={String(tidy(result))} />
          </li>
        );
      })}
    </ul>
  );
}
