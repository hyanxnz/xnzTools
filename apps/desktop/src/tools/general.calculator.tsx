import { useMemo } from "react";
import { useToolState } from "@/app/store";
import { evaluate, tidy } from "@/lib/calc";
import { getLang, t } from "@/lib/i18n";
import { CopyButton } from "@/ui";

interface Line {
  expr: string;
  value: number;
}

export default function Calculator() {
  const [{ expr, log }, set] = useToolState("general.calculator", { expr: "", log: [] as Line[] });
  const value = useMemo(() => evaluate(expr), [expr]);
  const show = (n: number) => tidy(n).toLocaleString(getLang(), { maximumFractionDigits: 10 });
  const keep = () => {
    if (value === null || !expr.trim()) return;
    set((s) => ({ log: [{ expr: expr.trim(), value }, ...s.log].slice(0, 100), expr: String(tidy(value)) }));
  };
  return (
    <div className="calc">
      <input
        className="calc-input mono"
        // biome-ignore lint/a11y/noAutofocus: the screen is one field
        autoFocus
        value={expr}
        spellCheck={false}
        placeholder="(1200 - 15%) / 3"
        aria-label={t("general.calculator.s.expression")}
        onChange={(e) => set({ expr: e.target.value })}
        onKeyDown={(e) => e.key === "Enter" && keep()}
      />
      <div className="calc-result" aria-live="polite">
        <span className={`mono selectable ${value === null ? "faint" : ""}`}>{value === null ? (expr.trim() ? "…" : "0") : show(value)}</span>
        {value !== null && <CopyButton text={String(tidy(value))} />}
      </div>
      <p className="field-hint">{t("general.calculator.s.hint")}</p>
      {log.length > 0 && (
        <ul className="calc-log scroll" aria-label={t("ui.history")}>
          {log.map((l, i) => (
            // biome-ignore lint/suspicious/noArrayIndexKey: the same sum can be done twice
            <li key={i}>
              <button type="button" className="menu-item" onClick={() => set({ expr: l.expr })}>
                <span className="mono dim ellipsis grow">{l.expr}</span>
                <span className="mono">{show(l.value)}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
