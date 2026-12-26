import { Eye, EyeSlash, FolderOpen, X } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { bytes, parseSize } from "@/lib/format";
import { optionLabel, paramHint, paramLabel, t } from "@/lib/i18n";
import { ipc } from "@/lib/ipc";
import type { Param, ParamValue, ParamValues } from "@/lib/types";
import { Button, Field, IconButton, Segmented, Select, Switch } from "@/ui";

export const visible = (p: Param, values: ParamValues) =>
  (p.when ?? []).every(([key, any]) => any.some((v) => v === values[key]));

const isSlider = (p: Param) =>
  p.min !== undefined && p.max !== undefined && ((p.type === "int" && p.max - p.min <= 400) || p.type === "float");

/** Free text that only commits once it parses, so a half-typed number never reaches the tool. */
function Parsed({
  id,
  value,
  show,
  parse,
  describedBy,
  placeholder,
  onChange,
  className = "",
  invalid,
}: {
  id?: string;
  value: ParamValue;
  show: (v: ParamValue) => string;
  parse: (s: string) => ParamValue | null;
  describedBy?: string;
  placeholder?: string;
  onChange: (v: ParamValue) => void;
  className?: string;
  invalid?: boolean;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: an outside change (preset, reset) replaces the draft
  useEffect(() => setDraft(null), [value]);
  const bad = draft !== null && parse(draft) === null;
  return (
    <input
      id={id}
      className={`input ${className}`}
      inputMode="decimal"
      value={draft ?? show(value)}
      placeholder={placeholder}
      aria-invalid={bad || invalid}
      aria-describedby={describedBy}
      onChange={(e) => {
        setDraft(e.target.value);
        const v = parse(e.target.value);
        if (v !== null && v !== value) onChange(v);
      }}
      onBlur={() => setDraft(null)}
    />
  );
}

function NumberField({
  p,
  id,
  value,
  onChange,
  describedBy,
  label,
}: {
  p: Param;
  id: string;
  value: number;
  onChange: (v: number) => void;
  describedBy?: string;
  label: string;
}) {
  const { min = 0, max = 100 } = p;
  const step = p.type === "int" ? 1 : (p.step ?? 0.1);
  // Zero on a dimension means "work it out", so say that instead of showing 0.
  const zeroIsAuto = min === 0 && ["width", "height"].includes(p.key);
  const parse = (s: string) => {
    if (zeroIsAuto && !s.trim()) return 0;
    const n = Number(s.trim().replace(",", "."));
    return s.trim() && Number.isFinite(n) && n >= min && n <= max && (p.type === "float" || Number.isInteger(n))
      ? n
      : null;
  };
  const box = (
    <div className="unit-box" data-unit={p.unit ?? undefined}>
      <Parsed
        id={id}
        value={value}
        show={(v) => (zeroIsAuto && v === 0 ? "" : String(v))}
        parse={parse}
        placeholder={zeroIsAuto ? t("ui.auto") : undefined}
        describedBy={describedBy}
        onChange={(v) => onChange(v as number)}
        className="mono"
      />
    </div>
  );
  if (!isSlider(p)) return box;
  return (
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
        onDoubleClick={() => onChange(p.default as number)}
      />
      {box}
    </div>
  );
}

export function ColorField({
  id,
  value,
  onChange,
  describedBy,
}: {
  id?: string;
  value: string;
  onChange: (v: string) => void;
  describedBy?: string;
}) {
  const opaque = value.slice(0, 7);
  return (
    <div className="color-input">
      <span className="swatch">
        <span style={{ background: value }} />
        <input
          type="color"
          aria-label={t("ui.pick_color")}
          value={/^#[\da-f]{6}$/i.test(opaque) ? opaque : "#000000"}
          onChange={(e) => onChange(e.target.value + (value.length === 9 ? value.slice(7) : ""))}
        />
      </span>
      <Parsed
        id={id}
        className="mono"
        value={value}
        describedBy={describedBy}
        show={String}
        parse={(s) =>
          /^#?([\da-f]{6}|[\da-f]{8})$/i.test(s.trim()) ? `#${s.trim().replace("#", "").toLowerCase()}` : null
        }
        onChange={(v) => onChange(v as string)}
      />
    </div>
  );
}

function PasswordField({
  id,
  value,
  onChange,
  describedBy,
}: {
  id: string;
  value: string;
  onChange: (v: string) => void;
  describedBy?: string;
}) {
  const [shown, setShown] = useState(false);
  return (
    <div className="row" style={{ gap: 4 }}>
      <input
        id={id}
        className="input"
        type={shown ? "text" : "password"}
        autoComplete="off"
        spellCheck={false}
        value={value}
        aria-describedby={describedBy}
        onChange={(e) => onChange(e.target.value)}
      />
      <IconButton
        label={t(shown ? "ui.hide" : "ui.show")}
        icon={shown ? <EyeSlash size={15} /> : <Eye size={15} />}
        onClick={() => setShown(!shown)}
      />
    </div>
  );
}

export function ParamField({
  tool,
  p,
  value,
  onChange,
  error,
}: {
  tool: string;
  p: Param;
  value: ParamValue;
  onChange: (v: ParamValue) => void;
  error?: string;
}) {
  const label = paramLabel(tool, p.key);
  const hint = paramHint(tool, p.key);
  const options = (p.options ?? []).map((o) => ({ value: o, label: optionLabel(tool, p.key, o) }));
  const compact =
    options.length > 1 && options.length <= 4 && options.reduce((n, o) => n + o.label.length + 3, 0) <= 36;
  return (
    <Field label={label} hint={hint} error={error} inline={p.type === "bool"}>
      {({ id, describedBy }) => {
        switch (p.type) {
          case "bool":
            return <Switch checked={value === true} onChange={onChange} labelledBy={`${id}-l`} />;
          case "int":
          case "float":
            return (
              <NumberField
                p={p}
                id={id}
                label={label}
                value={Number(value)}
                onChange={onChange}
                describedBy={describedBy}
              />
            );
          case "select":
            return compact ? (
              <Segmented label={label} value={String(value)} options={options} onChange={onChange} />
            ) : (
              <Select id={id} value={String(value)} options={options} onChange={onChange} />
            );
          case "color":
            return <ColorField id={id} value={String(value)} onChange={onChange} describedBy={describedBy} />;
          case "size":
            return (
              <Parsed
                id={id}
                className="mono"
                value={value}
                show={(v) => (v === 0 ? "" : bytes(Number(v)))}
                parse={(s) => (s.trim() ? parseSize(/[a-z]/i.test(s) ? s : `${s} MB`) : 0)}
                placeholder={t("ui.size_example")}
                describedBy={describedBy}
                onChange={onChange}
              />
            );
          case "password":
            return <PasswordField id={id} value={String(value)} onChange={onChange} describedBy={describedBy} />;
          case "file":
            return (
              <div className="row" style={{ gap: 4 }}>
                <Button
                  id={id}
                  className="grow"
                  icon={<FolderOpen size={15} />}
                  onClick={async () => {
                    const [f] = await ipc.pickFiles(p.kinds ?? [], false);
                    if (f) onChange(f);
                  }}
                >
                  <span className="ellipsis">{value ? String(value).split(/[\\/]/).pop() : t("ui.choose_file")}</span>
                </Button>
                {value && <IconButton label={t("ui.clear")} icon={<X size={14} />} onClick={() => onChange("")} />}
              </div>
            );
          default:
            return p.multiline ? (
              <textarea
                id={id}
                className="input"
                rows={4}
                value={String(value)}
                aria-describedby={describedBy}
                onChange={(e) => onChange(e.target.value)}
              />
            ) : (
              <input
                id={id}
                className={`input ${p.type === "text" ? "" : "mono"}`}
                value={String(value)}
                spellCheck={false}
                placeholder={p.type === "time" ? "0:00" : p.type === "pages" ? t("ui.pages_example") : undefined}
                aria-describedby={describedBy}
                aria-invalid={!!error}
                onChange={(e) => onChange(e.target.value)}
              />
            );
        }
      }}
    </Field>
  );
}
