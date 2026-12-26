import { ArrowClockwise } from "@phosphor-icons/react";
import { useEffect, useMemo, useState } from "react";
import { toastError, useToolState } from "@/app/store";
import { t } from "@/lib/i18n";
import { call } from "@/lib/ipc";
import { fold } from "@/lib/search";
import { CopyButton, IconButton, Switch } from "@/ui";
import { reveal } from "@/workbench/FileTable";
import { Rows } from "@/workbench/Pieces";
import { Slide } from "@/workbench/Screen";
import type { FontFamily, FontsListResult } from "./api/system";

const r = (s: string) => t(`design.fonts.r.${s}`);

export default function Fonts() {
  const [{ text, size, query, mono, at }, set] = useToolState("design.fonts", {
    text: "",
    size: 28,
    query: "",
    mono: false,
    at: "",
  });
  const [families, setFamilies] = useState<FontFamily[]>([]);
  const load = (refresh: boolean) =>
    void call<FontsListResult>("fonts.list", { refresh })
      .then((x) => setFamilies(x.families))
      .catch(toastError);
  // biome-ignore lint/correctness/useExhaustiveDependencies: once on opening
  useEffect(() => load(false), []);
  const shown = useMemo(
    () => families.filter((f) => (!mono || f.monospaced) && fold(f.name).includes(fold(query.trim()))),
    [families, query, mono],
  );
  const sample = text || t("design.fonts.s.sample");
  const now = families.find((f) => f.name === at);
  return (
    <div className="split rev">
      <div className="split-main flush">
        <div className="param-strip">
          <input
            className="input"
            style={{ width: 180 }}
            value={query}
            placeholder={t("ui.filter")}
            aria-label={t("ui.filter")}
            onChange={(e) => set({ query: e.target.value })}
          />
          <input
            className="input grow"
            value={text}
            placeholder={t("design.fonts.s.sample")}
            aria-label={t("p.text")}
            onChange={(e) => set({ text: e.target.value })}
          />
        </div>
        <Rows
          key={size}
          label={t("design.fonts.name")}
          height={Math.round(size * 1.35 + 34)}
          items={shown}
          row={(f) => (
            <button type="button" className="font-row" aria-pressed={f.name === at} onClick={() => set({ at: f.name })}>
              <span className="faint">
                {f.name} {f.styles.length > 1 && <span className="num">{f.styles.length}</span>}
              </span>
              <span
                className="ellipsis"
                style={{ fontFamily: `"${f.name.replace(/["\\]/g, "")}"`, fontSize: size, lineHeight: 1.35 }}
              >
                {sample}
              </span>
            </button>
          )}
        />
      </div>
      <div className="split-controls scroll">
        <Slide label={t("p.size")} min={10} max={96} unit="px" value={size} onChange={(v) => set({ size: v })} />
        <label className="row">
          <Switch checked={mono} label={t("design.fonts.s.mono_only")} onChange={(v) => set({ mono: v })} />{" "}
          {t("design.fonts.s.mono_only")}
        </label>
        <div className="row dim">
          <span className="grow">{t("design.fonts.s.n_families", { n: shown.length })}</span>
          <IconButton small label={r("refresh")} icon={<ArrowClockwise size={14} />} onClick={() => load(true)} />
        </div>
        {now && (
          <section className="stack" style={{ gap: 8 }}>
            <div className="row">
              <h2 className="grow selectable">{now.name}</h2>
              <CopyButton text={now.name} />
            </div>
            <p className="dim">
              {[
                now.monospaced && r("monospaced"),
                now.supports_latin && r("supports_latin"),
                now.supports_latin_ext && r("supports_latin_ext"),
              ]
                .filter(Boolean)
                .join(", ")}
            </p>
            <h3>{r("styles")}</h3>
            <ul>
              {now.styles.map((s) => (
                <li key={`${s.path}${s.index}${s.weight}${s.italic}${s.stretch}`}>
                  <button type="button" className="menu-item" data-tip={s.path} onClick={() => reveal(s.path)}>
                    <span
                      className="grow ellipsis"
                      style={{
                        fontFamily: `"${now.name.replace(/["\\]/g, "")}"`,
                        fontWeight: s.weight,
                        fontStyle: s.italic ? "italic" : "normal",
                        fontStretch: `${s.stretch}%`,
                        fontSize: 16,
                      }}
                    >
                      {sample}
                    </span>
                    <span className="num faint">
                      {s.weight}
                      {s.italic && ` ${r("italic").toLowerCase()}`}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          </section>
        )}
      </div>
    </div>
  );
}
