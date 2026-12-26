import { parseColor } from "@/lib/color";
import type { ParamValues } from "@/lib/types";

export interface Detected {
  tool: string;
  params?: ParamValues;
  /** State handed to the tool's screen. */
  state: (text: string) => Record<string, unknown>;
}

const input = (text: string) => ({ input: text });
const as = (key: string) => (text: string) => ({ [key]: text });

/** Guesses what a piece of text is, most specific first. Runs locally and stores nothing. */
export function detectText(text: string): Detected[] {
  const s = text.trim();
  const out: Detected[] = [];
  const add = (tool: string, state: Detected["state"] = input, params?: ParamValues) =>
    out.push({ tool, state, params });
  if (!s || s.length > 5_000_000) return out;
  const one = !/\s/.test(s);
  if (/^eyJ[\w-]+\.[\w-]+\.[\w-]*$/.test(s)) add("dev.jwt", as("token"));
  if (/^[[{]/.test(s) && /[\]}]$/.test(s)) {
    add("dev.json");
    add("dev.data");
    add("dev.json_types");
  }
  if (/^https?:\/\/\S+$/i.test(s)) {
    add("dev.url_parts");
    add("general.qr", as("text"));
  }
  if (/^<[?!a-z]/i.test(s) && s.endsWith(">")) add("dev.xml");
  if (s.length < 60 && parseColor(s)) add("design.color", as("value"));
  if (/^\d{10}$|^\d{13}$/.test(s) || /^\d{4}-\d\d-\d\d[T ]\d\d:\d\d/.test(s)) add("dev.timestamp");
  if (/^(\d{1,3}\.){3}\d{1,3}\/\d{1,2}$/.test(s)) add("net.cidr");
  if (/^(\d{3}\.?\d{3}\.?\d{3}-?\d{2}|[\dA-Z]{2}\.?[\dA-Z]{3}\.?[\dA-Z]{3}\/?[\dA-Z]{4}-?\d{2})$/i.test(s))
    add("br.documents", input, { mode: "validate" });
  if (/^\s*(select|insert|update|delete|create|with|alter)\s[\s\S]*\b(from|into|set|table|as)\b/i.test(s))
    add("dev.sql");
  if (
    one &&
    s.length >= 16 &&
    s.length % 4 === 0 &&
    /^[A-Za-z0-9+/]+={0,2}$/.test(s) &&
    /[A-Z]/.test(s) &&
    /[a-z]/.test(s)
  )
    add("dev.base64", input, { mode: "decode" });
  if (/%[\dA-F]{2}/i.test(s) && one) add("dev.url", input, { mode: "decode" });
  if (/&(#\d+|#x[\da-f]+|[a-z]+);/i.test(s)) add("dev.entities", input, { mode: "decode" });
  if (/(^|\n)(#{1,6} |[-*] |```)/.test(s)) add("dev.markdown", as("text"));
  const lines = s.split("\n");
  if (lines.length > 1) {
    const cols = lines.slice(0, 5).map((l) => l.split(/[;,\t]/).length);
    if (cols[0]! > 1 && cols.every((c) => c === cols[0])) add("dev.csv", as("text"));
    add("text.lines");
  }
  if (s.length > 40) add("text.stats");
  return out.filter((d, i) => out.findIndex((x) => x.tool === d.tool) === i);
}
