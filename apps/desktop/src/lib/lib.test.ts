import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { evaluate, tidy } from "./calc";
import { contrast, formats, hslToRgb, oklchToRgb, parseColor, type RGB, rgbToHsl, rgbToOklch, toHex } from "./color";
import { bytes, clock, parseSize } from "./format";
import { type Entry, match, search, words } from "./search";
import { parseTime, showTime } from "./time";
import type { Param, ToolSpec } from "./types";
import { parseConversion, UNITS } from "./units";

describe("calculator", () => {
  it.each([
    ["2+3*4", 14],
    ["(2+3)*4", 20],
    ["-2^2", -4],
    ["2^3^2", 512],
    ["10/4", 2.5],
    ["200+10%", 220],
    ["200 - 10%", 180],
    ["15%*230", 34.5],
    ["1.234,56 + 1", 1235.56],
    ["1,234.56+1", 1235.56],
    ["0,1+0,2", 0.3],
    ["3 x 4", 12],
    ["sqrt(16)+pi*0", 4],
    ["0xff", 255],
    ["--3", 3],
  ])("%s = %d", (q, v) => expect(tidy(evaluate(q) ?? Number.NaN)).toBe(v));
  it.each(["", "2+", "abc", "1/0", "(2", "2 3", "alert(1)", "(".repeat(5000)])("rejects %s", (q) =>
    expect(evaluate(q)).toBeNull(),
  );
});

describe("units", () => {
  it.each([
    ["10 km em milhas", 6.21371192],
    ["10 km in miles", 6.21371192],
    ["72 f to c", 22.2222222],
    ["5,5 pol para cm", 13.97],
    ["1 gib em mb", 1073.741824],
    ["100 km/h em mph", 62.1371192],
    ["8 km/l para l/100km", 12.5],
  ])("%s", (q, v) => expect(parseConversion(q)?.result).toBeCloseTo(v, 5));
  it("refuses to mix dimensions", () => expect(parseConversion("10 km em kg")).toBeNull());
  it("has no ambiguous symbol inside a dimension", () => {
    for (const list of Object.values(UNITS)) {
      const syms = list.map((x) => x.names[0]);
      expect(new Set(syms).size).toBe(syms.length);
    }
  });
});

describe("format", () => {
  it("rounds across unit boundaries", () => {
    expect(bytes(999_999).endsWith("MB")).toBe(true);
    expect(bytes(500)).toBe("500 B");
  });
  it("parses sizes", () => {
    expect([parseSize("1,5 MB"), parseSize("500kb"), parseSize("2 GiB"), parseSize("x")]).toEqual([
      1_500_000,
      500_000,
      2147483648,
      null,
    ]);
  });
  it("shows clocks", () => expect([clock(65), clock(3725)]).toEqual(["1:05", "1:02:05"]));
});

describe("color", () => {
  it("round-trips through every model", () => {
    for (const hex of ["#ff7a1a", "#000000", "#ffffff", "#123456", "#808080"]) {
      const c = parseColor(hex)!;
      const rgb: RGB = [c[0], c[1], c[2]];
      expect(toHex(hslToRgb(rgbToHsl(rgb)))).toBe(hex);
      expect(toHex(oklchToRgb(rgbToOklch(rgb)))).toBe(hex);
      for (const [k, text] of Object.entries(formats(c)))
        if (["HEX", "RGB"].includes(k)) expect(toHex(parseColor(text)!)).toBe(hex);
    }
  });
  it("parses what people paste and nothing else", () => {
    expect(toHex(parseColor("255, 122, 26")!)).toBe("#ff7a1a");
    expect(toHex(parseColor("hsl(120deg 100% 50%)")!)).toBe("#00ff00");
    for (const no of ["1234", "10", "hello", "300,1,1", ""]) expect(parseColor(no)).toBeNull();
  });
  it("keeps every text/background pair readable in both themes", () => {
    const css = readFileSync("src/ui/tokens.css", "utf8");
    const blocks = {
      light: /:root \{([\s\S]*?)\n\}/.exec(css)![1]!,
      dark: /data-theme="dark"\] \{([\s\S]*?)\n\}/.exec(css)![1]!,
    };
    for (const [theme, block] of Object.entries(blocks)) {
      const get = (v: string): RGB => {
        const m =
          new RegExp(`--${v}: (oklch\\([^)]*\\))`).exec(block) ??
          new RegExp(`--${v}: (oklch\\([^)]*\\))`).exec(blocks.light);
        const c = parseColor(m![1]!)!;
        return [c[0], c[1], c[2]];
      };
      for (const bg of ["bg", "surface", "raised", "well"])
        for (const fg of ["text", "text-2", "text-3", "accent-text", "ok", "warn", "err"])
          expect(contrast(get(fg), get(bg)), `${theme}: ${fg} on ${bg}`).toBeGreaterThanOrEqual(4.5);
      expect(contrast(get("accent-ink"), get("accent")), `${theme}: ink on accent`).toBeGreaterThanOrEqual(4.5);
    }
  });
});

it("takes a percentage of something, in both languages", () => {
  expect(evaluate("15% of 200")).toBeCloseTo(30);
  expect(evaluate("15% de (100 + 100)")).toBeCloseTo(30);
});

describe("search", () => {
  const sel = (key: string, options: string[]): Param => ({
    key,
    type: "select",
    options,
    default: options[0]!,
    advanced: false,
    required: false,
  });
  const num = (key: string): Param => ({ key, type: "int", default: 0, advanced: false, required: false });
  const tool = (id: string, name: string, kw: string, accepts: string[], params: Param[]): Entry => ({
    id,
    kind: "tool",
    title: name,
    fields: [
      [3, words(name)],
      [2, words(kw)],
    ],
    spec: { id, accepts, params } as unknown as ToolSpec,
  });
  const entries = [
    tool(
      "image.compress",
      "Comprimir imagens",
      "diminuir, reduzir, foto, tamanho, menor, shrink",
      ["image"],
      [sel("mode", ["quality", "max_size"]), num("max_size")],
    ),
    tool(
      "image.convert",
      "Converter imagens",
      "png, jpg, webp, foto, formato",
      ["image"],
      [sel("format", ["webp", "jpg", "png"])],
    ),
    tool(
      "image.resize",
      "Redimensionar imagens",
      "dimensões, foto, resize",
      ["image"],
      [sel("mode", ["fit", "percent"]), num("width"), num("height"), num("percent")],
    ),
    tool("video.audio", "Extrair áudio", "mp4, mp3, som", ["video"], [sel("format", ["mp3", "wav"])]),
    tool("audio.convert", "Converter áudio", "mp3, wav, formato", ["audio"], [sel("format", ["mp3", "wav"])]),
    tool("dev.json", "Formatar JSON", "beautify, validar", ["text"], []),
  ];
  const top = (q: string) => search(entries, q)[0];
  it.each([
    ["comprimir foto ate 1mb", "image.compress"],
    ["diminuir imagem", "image.compress"],
    ["png para webp", "image.convert"],
    ["mp4 para mp3", "video.audio"],
    ["wav para mp3", "audio.convert"],
    ["redimensionar 1920x1080", "image.resize"],
    ["jsn formatar", "dev.json"],
    ["fromatar json", "dev.json"],
    ["quero deixar minha foto menor", "image.compress"],
    ["audio", "audio.convert"],
  ])("%s -> %s", (q, id) => expect(top(q)?.entry.id).toBe(id));
  it("fills parameters from the sentence", () => {
    expect(top("comprimir foto até 1,5 MB")?.params).toEqual({ mode: "max_size", max_size: 1_500_000 });
    expect(top("redimensionar 1920x1080")?.params).toEqual({ width: 1920, height: 1080 });
    expect(top("png para webp")?.params).toEqual({ format: "webp" });
    expect(top("redimensionar foto 50%")?.params).toEqual({ percent: 50, mode: "percent" });
  });
  it("ignores accents and finds nothing for noise", () => {
    expect(top("audio")?.entry.id).toBe(top("áudio")?.entry.id);
    expect(search(entries, "zzqx")).toEqual([]);
    expect(match("abc", "xyz")).toBe(0);
  });
  it("stays under 5 ms for a catalog of 150 tools", () => {
    const many = Array.from({ length: 25 }, () => entries).flat();
    const t = performance.now();
    for (let i = 0; i < 20; i++) search(many, "comprimir foto para 1mb");
    expect((performance.now() - t) / 20).toBeLessThan(5);
  });
});

describe("moments", () => {
  it("reads what the engine reads", () => {
    expect(["90", "1:30", "00:01:30.500", "1:30,5"].map(parseTime)).toEqual([90, 90, 90.5, 90.5]);
    expect(["", "a", "1:", "-1", "1:2:3:4"].map(parseTime)).toEqual([null, null, null, null, null]);
  });
  it("writes the same moment back", () => {
    expect([0, 5, 65.5, 3600, 3661.25, 59.999].map(showTime)).toEqual([
      "0:00",
      "0:05",
      "1:05.5",
      "1:00:00",
      "1:01:01.25",
      "1:00",
    ]);
    for (const s of [0.07, 12.34, 754.2, 9999.99]) expect(parseTime(showTime(s))).toBeCloseTo(s, 2);
  });
});

describe("search over the real catalogue", () => {
  const load = (lang: string) =>
    Object.assign(
      {},
      ...["image", "media", "pdf", "files", "text", "system", "catalog"].map((f) =>
        JSON.parse(readFileSync(`../../locales/${lang}/${f}.json`, "utf8")),
      ),
    ) as Record<string, string>;
  const kinds: Record<string, string[]> = {
    image: ["image"],
    svg: ["svg"],
    video: ["video"],
    audio: ["audio"],
    pdf: ["pdf"],
    files: ["any"],
  };
  const make = (lang: string): Entry[] => {
    const d = load(lang);
    return Object.keys(d)
      .filter((k) => /^\w+\.\w+\.name$/.test(k))
      .map((k) => {
        const id = k.slice(0, -5);
        return {
          id,
          kind: "tool",
          title: d[k]!,
          fields: [
            [3, words(d[k]!)],
            [2, words(d[`${id}.keywords`] ?? "")],
            [0.8, words(d[`${id}.desc`] ?? "")],
          ],
          spec: {
            id,
            accepts: id === "pdf.from_images" ? ["image"] : (kinds[id.split(".")[0]!] ?? []),
            params: [],
          } as unknown as ToolSpec,
        };
      });
  };
  const all = { "pt-BR": make("pt-BR"), en: make("en") };
  it.each([
    ["pt-BR", "foto menor", "image.compress"],
    ["pt-BR", "juntar pdf", "pdf.merge"],
    ["pt-BR", "tirar senha do pdf", "pdf.unlock"],
    ["pt-BR", "video em gif", "video.gif"],
    ["pt-BR", "arquivos repetidos", "files.duplicates"],
    ["pt-BR", "ler texto da imagem", "image.ocr"],
    ["pt-BR", "cortar video", "video.trim"],
    ["pt-BR", "gerar cpf", "br.documents"],
    ["pt-BR", "senha forte", "general.password"],
    ["pt-BR", "qr code", "general.qr"],
    ["pt-BR", "formatar json", "dev.json"],
    ["pt-BR", "o que ocupa espaço", "files.disk_usage"],
    ["pt-BR", "cor da tela", "design.color_picker"],
    ["pt-BR", "fotos em pdf", "pdf.from_images"],
    ["pt-BR", "video mais leve", "video.compress"],
    ["pt-BR", "ping", "net.ping"],
    ["en", "make photo smaller", "image.compress"],
    ["en", "merge pdf", "pdf.merge"],
    ["en", "duplicate files", "files.duplicates"],
    ["en", "text from image", "image.ocr"],
    ["en", "video to gif", "video.gif"],
    ["en", "rename many files", "files.rename"],
    ["en", "strong password", "general.password"],
    ["en", "jwt", "dev.jwt"],
  ] as const)("%s: %s -> %s", (lang, q, id) =>
    expect(
      search(all[lang], q)
        .slice(0, 2)
        .map((h) => h.entry.id),
    ).toContain(id),
  );
  it("answers every keystroke well inside a frame", () => {
    const sentence = "quero deixar minha foto menor que 1 mb para webp";
    for (let i = 1; i <= sentence.length; i++) search(all["pt-BR"], sentence.slice(0, i));
    const times: number[] = [];
    for (let i = 1; i <= sentence.length; i++) {
      const t = performance.now();
      search(all["pt-BR"], sentence.slice(0, i));
      times.push(performance.now() - t);
    }
    times.sort((a, b) => a - b);
    if (process.env.SHOW) console.log(`median ${times[times.length >> 1]} ms, worst ${times.at(-1)} ms`);
    // The goal is 5 ms; the limit here leaves room for a busy build machine.
    expect(times[times.length >> 1]).toBeLessThan(10);
  });
});
