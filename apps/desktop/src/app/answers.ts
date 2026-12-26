import { evaluate, tidy } from "@/lib/calc";
import { formats, parseColor, toHex } from "@/lib/color";
import { getLang, t } from "@/lib/i18n";
import { ipc } from "@/lib/ipc";
import { fold } from "@/lib/search";
import type { ParamValues } from "@/lib/types";
import { parseConversion } from "@/lib/units";
import { defaults, useApp } from "./store";

export interface Answer {
  /** What was understood, e.g. "15% de 200". */
  label: string;
  value: string;
  /** What gets copied, when it differs from what is shown. */
  copy?: string;
  color?: string;
  tool?: string;
}

const show = (n: number) => tidy(n).toLocaleString(getLang(), { maximumFractionDigits: 10 });

/** Answers worth giving without opening anything. Pure and instant. */
export function answer(query: string): Answer[] {
  const q = query.trim();
  if (!q) return [];
  const out: Answer[] = [];
  const conv = parseConversion(q);
  if (conv) {
    const v = show(conv.result);
    out.push({
      label: `${show(conv.value)} ${conv.from.names[0]}`,
      value: `${v} ${conv.to.names[0]}`,
      copy: String(tidy(conv.result)),
      tool: "general.units",
    });
  }
  const pct = /^\s*([\d.,]+)\s*%\s*(?:de|of)\s*([\d.,]+)\s*$/i.exec(q);
  const value = pct
    ? evaluate(`(${pct[1]}%)*(${pct[2]})`)
    : /[+\-*/^%x×÷(]/.test(q) || /^\w+\(/.test(q)
      ? evaluate(q)
      : null;
  if (value !== null && !conv && !/^-?[\d.,]+$/.test(q))
    out.push({ label: q, value: show(value), copy: String(tidy(value)), tool: "general.calculator" });
  const c = q.length > 2 ? parseColor(q) : null;
  if (c) {
    const f = formats(c);
    out.push({
      label: f.HEX ?? toHex(c),
      value: `${f.RGB}  ${f.HSL}`,
      copy: f.HEX,
      color: toHex(c),
      tool: "design.color",
    });
  }
  return out;
}

const MAKERS: { words: string[]; label: string; tool: string; params: ParamValues }[] = [
  { words: ["uuid", "guid"], label: "UUID v4", tool: "dev.uuid", params: { count: 1 } },
  { words: ["senha", "password", "pass"], label: "ui.a_password", tool: "general.password", params: { count: 1 } },
  { words: ["cpf"], label: "CPF", tool: "br.documents", params: { mode: "generate", kind: "cpf", count: 1 } },
  { words: ["cnpj"], label: "CNPJ", tool: "br.documents", params: { mode: "generate", kind: "cnpj", count: 1 } },
];

/** One-word generators ("uuid", "senha", "cpf"), made by the same tools the screens use. */
export async function generate(query: string): Promise<Answer[]> {
  const w = fold(query.trim());
  const m = w.length >= 3 && MAKERS.find((x) => x.words.includes(w));
  const spec = m && useApp.getState().tools.get(m.tool);
  if (!spec) return [];
  const known = Object.fromEntries(Object.entries(m.params).filter(([k]) => spec.params.some((p) => p.key === k)));
  const out = await ipc.runText(m.tool, "", { ...defaults(spec), ...known });
  const value = out.text.split("\n")[0]?.trim();
  return value ? [{ label: m.label.startsWith("ui.") ? t(m.label) : m.label, value, tool: m.tool }] : [];
}
