import { type ReactNode, useEffect, useState } from "react";
import { t } from "@/lib/i18n";
import { CopyButton } from "@/ui";

/** Controls on the left, result on the right. The layout most dedicated screens share. */
export function Split({ controls, children, mat }: { controls: ReactNode; children: ReactNode; mat?: boolean }) {
  return (
    <div className="split">
      <div className="split-controls scroll">{controls}</div>
      <div className={`split-main scroll ${mat ? "mat" : ""}`}>{children}</div>
    </div>
  );
}

/** Label, value, copy. `value` is copied as shown unless `copy` says otherwise. */
export function Values({
  rows,
  big,
}: {
  rows: { label: ReactNode; value: string; copy?: string; key?: string }[];
  big?: boolean;
}) {
  return (
    <dl className={`facts ${big ? "big" : ""}`}>
      {rows.map((r, i) => (
        <div key={r.key ?? (typeof r.label === "string" ? r.label : i)} className="report-row">
          <dt className="dim">{r.label}</dt>
          <dd className="selectable mono">{r.value}</dd>
          <CopyButton text={r.copy ?? r.value} />
        </div>
      ))}
    </dl>
  );
}

/** Number box that accepts a decimal comma and reports only complete numbers. */
export function Num({
  value,
  onChange,
  label,
  width = 110,
  min,
  max,
  id,
}: {
  value: number;
  onChange: (v: number) => void;
  label?: string;
  width?: number | string;
  min?: number;
  max?: number;
  id?: string;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: an outside change replaces what was being typed
  useEffect(() => setDraft(null), [value]);
  const parse = (s: string) => {
    const n = Number(s.trim().replace(",", "."));
    return s.trim() && Number.isFinite(n) && n >= (min ?? -Infinity) && n <= (max ?? Infinity) ? n : null;
  };
  return (
    <input
      id={id}
      className="input mono"
      style={{ width }}
      inputMode="decimal"
      aria-label={label}
      aria-invalid={draft !== null && parse(draft) === null}
      value={draft ?? String(value)}
      onChange={(e) => {
        setDraft(e.target.value);
        const n = parse(e.target.value);
        if (n !== null) onChange(n);
      }}
      onBlur={() => setDraft(null)}
    />
  );
}

/** Slider with its number, for screens that build something by eye. */
export function Slide({
  label,
  value,
  onChange,
  min,
  max,
  step = 1,
  unit = "",
}: {
  label: string;
  value: number;
  onChange: (v: number) => void;
  min: number;
  max: number;
  step?: number;
  unit?: string;
}) {
  return (
    <div className="stack" style={{ gap: 3 }}>
      <span className="field-label">{label}</span>
      <div className="slider-row">
        <input
          type="range"
          className="slider"
          aria-label={label}
          min={min}
          max={max}
          step={step}
          value={value}
          style={{ "--fill": `${((value - min) / (max - min)) * 100}%` } as React.CSSProperties}
          onChange={(e) => onChange(Number(e.target.value))}
        />
        <div className="unit-box" data-unit={unit || undefined}>
          <Num label={label} value={value} min={min} max={max} width="100%" onChange={onChange} />
        </div>
      </div>
    </div>
  );
}

/** Finished code with a copy button in its corner. */
export function CodeOut({ code }: { code: string }) {
  return (
    <div className="code-out">
      <pre className="mono selectable">{code}</pre>
      <CopyButton text={code}>{t("ui.copy")}</CopyButton>
    </div>
  );
}
