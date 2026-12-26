import type { FileKind, ParamValues, ToolSpec } from "./types";

export interface Entry {
  id: string;
  kind: "tool" | "command" | "workflow";
  title: string;
  /** Weighted fields, best first: names, keywords, description. */
  fields: [weight: number, words: string[]][];
  spec?: ToolSpec;
}

export interface Hit {
  entry: Entry;
  score: number;
  /** Parameters understood from the query, e.g. "até 1 MB". */
  params: ParamValues;
}

export const fold = (s: string) => s.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
export const words = (s: string) =>
  fold(s)
    .split(/[^\p{L}\p{N}#+]+/u)
    .filter(Boolean);

const STOP = new Set(
  words(
    `a o os as um uma de da do das dos em no na nos nas para pra pro por com e ou que quero preciso como meu minha meus minhas
     the an to of for in on into with and or how i want need my from as at ate max maximo menos menor than under below less`,
  ),
);

/** Everyday words for the same action. The first of each line is the one tools use in their keywords. */
const SAME = new Map<string, string>();
for (const line of [
  "diminuir menor menores pequeno pequena leve encolher reduzir pesado pesada",
  "shrink smaller small lighter reduce heavy",
  "juntar unir mesclar combinar emendar",
  "merge join combine unite",
  "remover tirar apagar excluir limpar",
  "remove delete erase clear",
  "converter transformar virar mudar trocar",
  "convert transform change turn",
  "cortar recortar aparar",
  "trim cut crop",
]) {
  const [first, ...rest] = line.split(" ");
  for (const w of rest) SAME.set(w, first!);
}

const EXT_KIND: Record<string, FileKind> = {};
for (const [kind, exts] of Object.entries({
  image:
    "png jpg jpeg webp avif gif bmp tiff ico heic heif jxl foto fotos imagem imagens photo photos image images picture print",
  svg: "svg",
  video: "mp4 mkv webm mov avi wmv flv video videos",
  audio: "mp3 wav flac ogg opus m4a aac wma audio audios musica musicas music song",
  pdf: "pdf pdfs",
  archive: "zip 7z tar rar gz",
  text: "txt json xml yaml toml csv md",
})) {
  for (const e of exts.split(" ")) EXT_KIND[e] = kind as FileKind;
}

/** Word similarity: 1 exact, less for prefix, substring and one-typo matches, 0 for none. */
export function match(q: string, w: string): number {
  if (q === w) return 1;
  if (w.startsWith(q)) return 0.62 + 0.3 * (q.length / w.length);
  // "redimensionando" still finds "redimensionar".
  if (q.length >= 6 && w.length >= 6 && q.slice(0, 6) === w.slice(0, 6)) return 0.55;
  if (q.length >= 3 && w.includes(q)) return 0.35;
  if (q.length >= 4 && Math.abs(q.length - w.length) <= 1 && oneEdit(q, w)) return 0.45;
  return 0;
}

/** True when the words differ by one insertion, deletion, substitution or swap of neighbors. */
function oneEdit(a: string, b: string): boolean {
  let i = 0;
  while (i < a.length && a[i] === b[i]) i++;
  const ra = a.slice(i);
  const rb = b.slice(i);
  return (
    ra.slice(1) === rb.slice(1) ||
    ra === rb.slice(1) ||
    ra.slice(1) === rb ||
    (ra.length > 1 && ra[0] === rb[1] && ra[1] === rb[0] && ra.slice(2) === rb.slice(2))
  );
}

interface Intent {
  tokens: string[];
  size?: number;
  dims?: [number, number];
  percent?: number;
  target?: string;
  sources: Set<FileKind>;
}

const UNIT = { k: 1e3, m: 1e6, g: 1e9 } as const;

export function parseIntent(query: string): Intent {
  let q = fold(query);
  const out: Intent = { tokens: [], sources: new Set() };
  q = q.replace(/(\d+(?:[.,]\d+)?)\s*([kmg])b\b/g, (_, n: string, u: keyof typeof UNIT) => {
    out.size = Math.round(Number(n.replace(",", ".")) * UNIT[u]);
    return " ";
  });
  q = q.replace(/\b(\d{2,5})\s*x\s*(\d{2,5})\b/g, (_, w: string, h: string) => {
    out.dims = [Number(w), Number(h)];
    return " ";
  });
  q = q.replace(/\b(\d{1,3})\s*%/g, (_, n: string) => {
    out.percent = Number(n);
    return " ";
  });
  const m = /\b(?:para|pra|em|to|into|as)\s+(?:\.)?([a-z0-9]{2,5})\b/.exec(q);
  if (m?.[1] && (EXT_KIND[m[1]] || ["epub"].includes(m[1]))) out.target = m[1] === "jpeg" ? "jpg" : m[1];
  // "menor que 1 MB" is a limit; "foto menor" is what to do.
  out.tokens = words(q).filter((w) => !STOP.has(w) || (w === "menor" && out.size === undefined));
  for (const w of out.tokens) if (EXT_KIND[w] && w !== out.target) out.sources.add(EXT_KIND[w]);
  return out;
}

function understand(spec: ToolSpec, i: Intent): { params: ParamValues; bonus: number } {
  const params: ParamValues = {};
  let bonus = 0;
  const p = (key: string) => spec.params.find((x) => x.key === key);
  const mode = p("mode")?.options ?? [];
  if (i.size !== undefined && p("max_size")) {
    params.max_size = i.size;
    if (mode.includes("max_size")) params.mode = "max_size";
    bonus += 1.5;
  }
  if (i.dims && p("width") && p("height")) {
    [params.width, params.height] = i.dims;
    bonus += 1.5;
  }
  if (i.percent !== undefined && p("percent")) {
    params.percent = i.percent;
    if (mode.includes("percent")) params.mode = "percent";
    bonus += 1;
  }
  if (i.target && p("format")?.options?.includes(i.target)) {
    params.format = i.target;
    // Converting is the plain reading of "x para y"; other tools with a format option come after.
    bonus += spec.id.endsWith(".convert") ? 2 : 1;
  }
  for (const s of i.sources) if (spec.accepts.includes(s)) bonus += 0.8;
  return { params, bonus };
}

export function search(entries: Entry[], query: string, boost: (id: string) => number = () => 0, limit = 40): Hit[] {
  const intent = parseIntent(query);
  const { tokens } = intent;
  if (!tokens.length && intent.size === undefined && !intent.dims) return [];
  const strict: Hit[] = [];
  const loose: Hit[] = [];
  for (const entry of entries) {
    let score = 0;
    let missing = 0;
    for (const q of tokens) {
      let best = 0;
      for (const [weight, ws] of entry.fields) for (const w of ws) best = Math.max(best, weight * match(q, w));
      const same = SAME.get(q);
      if (same && best < 1.6)
        for (const [weight, ws] of entry.fields) if (ws.includes(same)) best = Math.max(best, weight * 0.85);
      // "foto" is met by any tool that takes pictures, even if it never says so.
      const kind = EXT_KIND[q];
      if (kind && entry.spec?.accepts.includes(kind)) best = Math.max(best, 1);
      if (best < 0.4) missing++;
      else score += best;
    }
    const got = entry.spec ? understand(entry.spec, intent) : { params: {}, bonus: 0 };
    if (!score && !(tokens.length === 0 && got.bonus)) continue;
    const hit = {
      entry,
      params: got.params,
      score: score / Math.max(1, tokens.length) + got.bonus * 0.5 + boost(entry.id),
    };
    if (missing === 0) strict.push(hit);
    else if (missing < tokens.length) loose.push({ ...hit, score: hit.score * 0.6 ** missing });
  }
  const by = (a: Hit, b: Hit) => b.score - a.score || a.entry.title.localeCompare(b.entry.title);
  // Partial matches only help when a sentence matched nothing in full.
  return (strict.length >= 3 ? strict.sort(by) : [...strict.sort(by), ...loose.sort(by)]).slice(0, limit);
}
