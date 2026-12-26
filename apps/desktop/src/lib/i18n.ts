import { useSyncExternalStore } from "react";

export type Lang = "pt-BR" | "en";
type Dict = Record<string, string>;

const loaders: Record<Lang, () => Promise<{ default: Dict }>> = {
  "pt-BR": () => import("./locale.pt-BR"),
  en: () => import("./locale.en"),
};
const dicts: Partial<Record<Lang, Dict>> = {};
let lang: Lang = "pt-BR";
const listeners = new Set<() => void>();

export async function loadLang(l: Lang): Promise<Dict> {
  dicts[l] ??= (await loaders[l]()).default;
  return dicts[l];
}

export async function setLang(l: Lang) {
  await loadLang(l);
  lang = l;
  document.documentElement.lang = l;
  for (const f of listeners) f();
}

export const getLang = () => lang;
export const useLang = () =>
  useSyncExternalStore((f) => {
    listeners.add(f);
    return () => listeners.delete(f);
  }, getLang);

export const has = (key: string, l: Lang = lang) => dicts[l]?.[key] !== undefined;

/** Looks a key up, filling `{placeholders}`. `{n|file|files}` picks a plural form. */
export function t(key: string, args?: Record<string, string | number>, l: Lang = lang): string {
  const s = dicts[l]?.[key] ?? dicts.en?.[key] ?? key;
  return args ? fill(s, args, l) : s;
}

export function fill(s: string, args: Record<string, string | number>, l: Lang = lang): string {
  return s.replace(/\{(\w+)(?:\|([^|}]*)\|([^}]*))?\}/g, (whole, k: string, one?: string, many?: string) => {
    const v = args[k];
    if (v === undefined) return whole;
    if (one !== undefined) return new Intl.PluralRules(l).select(Number(v)) === "one" ? one : (many ?? "");
    return typeof v === "number" ? v.toLocaleString(l) : v;
  });
}

/** First key that exists, for tool-specific text with a shared fallback. */
export function tAny(keys: string[], fallback: string): string {
  const k = keys.find((k) => has(k));
  return k ? t(k) : fallback;
}

export const toolName = (id: string) => t(`${id}.name`);
export const toolDesc = (id: string) => t(`${id}.desc`);
export const paramLabel = (tool: string, key: string) => tAny([`${tool}.p.${key}`, `p.${key}`], key);
export const paramHint = (tool: string, key: string) => tAny([`${tool}.h.${key}`], "");
export const optionLabel = (tool: string, key: string, opt: string) =>
  tAny([`${tool}.o.${key}.${opt}`, `o.${opt}`], opt.length <= 5 ? opt.toUpperCase() : opt);

export const errorText = (e: { code: string }) => t(`error.${e.code}`);
