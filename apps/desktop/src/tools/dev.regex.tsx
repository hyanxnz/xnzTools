import { useMemo } from "react";
import { useToolState } from "@/app/store";
import { errorText, t } from "@/lib/i18n";
import { useCall } from "@/lib/useCall";
import { CopyButton, Field, Switch } from "@/ui";
import { Rows } from "@/workbench/Pieces";
import { TextPane } from "@/workbench/TextInput";
import type { TextRegexResult } from "./api/text";

const k = (s: string, a?: Record<string, string | number>) => t(`dev.regex.s.${s}`, a);
const FLAGS = ["g", "i", "m", "s", "x"];

export default function Regex() {
  const [s, set] = useToolState("dev.regex", { pattern: "", flags: "g", input: "", replacing: false, replacement: "" });
  const { data, error } = useCall<TextRegexResult>(
    "text.regex",
    s.pattern
      ? { pattern: s.pattern, flags: s.flags, text: s.input, replacement: s.replacing ? s.replacement : null }
      : null,
    80,
  );
  // Neighbouring matches alternate, so two that touch are still two.
  const marks = useMemo(
    () =>
      (data?.matches ?? [])
        .filter((m) => m.end > m.start)
        .map((m, i) => ({ from: m.start, to: m.end, class: i % 2 ? "cm-hit odd" : "cm-hit" })),
    [data],
  );
  const bad = data?.error;
  return (
    <div className="text-bench">
      <div className="regex-bar">
        <div className={`regex-field ${bad ? "bad" : ""}`}>
          <span className="faint mono">/</span>
          <input
            autoFocus
            className="mono"
            spellCheck={false}
            value={s.pattern}
            placeholder="(\w+)@(\w+)"
            aria-label={k("pattern")}
            aria-invalid={!!bad}
            onChange={(e) => set({ pattern: e.target.value })}
          />
          <span className="faint mono">/</span>
          {FLAGS.map((f) => (
            <button
              key={f}
              type="button"
              className="flag mono"
              aria-pressed={s.flags.includes(f)}
              data-tip={k(`flag_${f}`)}
              aria-label={k(`flag_${f}`)}
              onClick={() => set({ flags: s.flags.includes(f) ? s.flags.replace(f, "") : s.flags + f })}
            >
              {f}
            </button>
          ))}
        </div>
        <Field label={k("replace")} inline>
          {({ id }) => <Switch checked={s.replacing} labelledBy={`${id}-l`} onChange={(v) => set({ replacing: v })} />}
        </Field>
        {s.replacing && (
          <input
            className="input mono"
            style={{ width: 220 }}
            spellCheck={false}
            value={s.replacement}
            placeholder="$2 $1"
            aria-label={k("replacement")}
            onChange={(e) => set({ replacement: e.target.value })}
          />
        )}
        <span className={bad || error ? "err-text" : "dim"} role="status">
          {bad
            ? `${bad.message}${bad.position === null ? "" : ` (${bad.position + 1})`}`
            : error
              ? errorText(error)
              : data && k("n_matches", { n: data.matches.length })}
        </span>
      </div>
      <div className="panes">
        <TextPane title={k("text")} value={s.input} onChange={(v) => set({ input: v })} marks={marks} />
        {s.replacing ? (
          <TextPane
            title={t("ui.output")}
            value={data?.replaced ?? ""}
            extra={data?.replaced != null && <CopyButton text={data.replaced}>{t("ui.copy")}</CopyButton>}
          />
        ) : (
          <section className="pane">
            <header className="pane-head">
              <h3>{k("matches")}</h3>
              <span className="grow" />
              {!!data?.matches.length && (
                <CopyButton text={() => data.matches.map((m) => s.input.slice(m.start, m.end)).join("\n")}>
                  {k("copy_all")}
                </CopyButton>
              )}
            </header>
            <Rows
              label={k("matches")}
              height={(m) => 30 + m.groups.length * 20}
              items={data?.matches ?? []}
              row={(m) => (
                <div className="match">
                  <span className="row mono" style={{ gap: 10 }}>
                    <span className="faint" style={{ width: 44 }}>
                      {m.line}
                    </span>
                    <span className="ellipsis">{s.input.slice(m.start, m.end) || "∅"}</span>
                  </span>
                  {m.groups.map((g, i) => (
                    <span key={i} className="row mono dim group-line">
                      <span className="faint">{data?.group_names[i] ?? i + 1}</span>
                      <span className="ellipsis">{g ? s.input.slice(g[0], g[1]) : "–"}</span>
                    </span>
                  ))}
                </div>
              )}
            />
          </section>
        )}
      </div>
    </div>
  );
}
