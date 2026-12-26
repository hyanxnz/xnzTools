// Every text the interface asks for must exist in both languages, with the same placeholders.
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";

const root = join(__dirname, "../../../../locales");
const read = (lang: string): Record<string, string> =>
  Object.assign({}, ...readdirSync(join(root, lang)).map((f) => JSON.parse(readFileSync(join(root, lang, f), "utf8"))));
const en = read("en");
const pt = read("pt-BR");

const src = join(__dirname, "..");
const files = (readdirSync(src, { recursive: true }) as string[]).filter(
  (f) => /\.tsx?$/.test(f) && !f.includes(".test."),
);
const source = files.map((f) => ({ file: f, text: readFileSync(join(src, f), "utf8") }));

/** Keys written out in the code, including those behind a screen's `k("x")` shorthand. */
function used(): Map<string, string> {
  const keys = new Map<string, string>();
  for (const { file, text } of source) {
    for (const m of text.matchAll(/\bt\(\s*"([\w.-]+)"/g)) keys.set(m[1]!, file);
    for (const m of text.matchAll(/\bt\([^()"]*\?\s*"([\w.-]+)"\s*:\s*"([\w.-]+)"/g))
      for (const k of [m[1]!, m[2]!]) keys.set(k, file);
    for (const [, name, prefix] of text.matchAll(/const (\w+) = \(s: string[^)]*\) => t\(`([\w.]+)\.\$\{s\}`/g)) {
      for (const m of text.matchAll(new RegExp(`\\b${name}\\(\\s*"([\\w.-]+)"`, "g")))
        keys.set(`${prefix}.${m[1]}`, file);
      for (const m of text.matchAll(new RegExp(`\\b${name}\\([^()"]*\\?\\s*"([\\w.-]+)"\\s*:\\s*"([\\w.-]+)"`, "g")))
        for (const k of [m[1]!, m[2]!]) keys.set(`${prefix}.${k}`, file);
    }
  }
  return keys;
}
const holes = (s: string) => [...s.matchAll(/(?<!\{)\{(\w+)/g)].map((m) => m[1]).sort();

describe("locales", () => {
  it("have every key the code uses", () => {
    const missing = [...used()].filter(([k]) => !en[k] || !pt[k]).map(([k, f]) => `${k}  (${f})`);
    expect(missing.sort()).toEqual([]);
  });
  it("have the same keys and placeholders in both languages", () => {
    expect(Object.keys(en).filter((k) => !(k in pt))).toEqual([]);
    expect(Object.keys(pt).filter((k) => !(k in en))).toEqual([]);
    const differ = Object.keys(en).filter(
      (k) => new Set(holes(en[k]!)).symmetricDifference(new Set(holes(pt[k] ?? ""))).size,
    );
    expect(differ).toEqual([]);
  });
});
