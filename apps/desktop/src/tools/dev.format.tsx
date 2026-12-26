import type { Plugin } from "prettier";
import { lazy, Suspense, useEffect, useState } from "react";
import { useToolState } from "@/app/store";
import { t } from "@/lib/i18n";
import type { Diagnostic } from "@/lib/types";
import { CopyButton, Field, Select, Switch } from "@/ui";
import { Num } from "@/workbench/Screen";

const Editor = lazy(() => import("@/ui/Editor"));
const k = (s: string) => t(`dev.format.s.${s}`);

type Load = () => Promise<unknown>;
const js: Load[] = [() => import("prettier/plugins/babel"), () => import("prettier/plugins/estree")];
const css: Load[] = [() => import("prettier/plugins/postcss")];
/** Only the plugins a language needs are loaded. */
const LANGS: Record<string, { label: string; parser: string; plugins: Load[]; editor?: string }> = {
  js: { label: "JavaScript / JSX", parser: "babel", plugins: js },
  ts: {
    label: "TypeScript / TSX",
    parser: "typescript",
    plugins: [() => import("prettier/plugins/typescript"), js[1]!],
  },
  css: { label: "CSS", parser: "css", plugins: css },
  scss: { label: "SCSS", parser: "scss", plugins: css },
  less: { label: "Less", parser: "less", plugins: css },
  html: {
    label: "HTML",
    parser: "html",
    plugins: [() => import("prettier/plugins/html"), ...js, ...css],
    editor: "html",
  },
  vue: { label: "Vue", parser: "vue", plugins: [() => import("prettier/plugins/html"), ...js, ...css], editor: "html" },
  markdown: {
    label: "Markdown",
    parser: "markdown",
    plugins: [() => import("prettier/plugins/markdown")],
    editor: "markdown",
  },
  yaml: { label: "YAML", parser: "yaml", plugins: [() => import("prettier/plugins/yaml")], editor: "yaml" },
  graphql: { label: "GraphQL", parser: "graphql", plugins: [() => import("prettier/plugins/graphql")] },
};

export default function Format() {
  const [s, set] = useToolState("dev.format", {
    input: "",
    lang: "js",
    width: 100,
    indent: 2,
    tabs: false,
    semi: true,
    single: false,
  });
  const [out, setOut] = useState("");
  const [bad, setBad] = useState<Diagnostic[]>([]);
  const lang = LANGS[s.lang]!;
  useEffect(() => {
    let live = true;
    const timer = setTimeout(async () => {
      if (!s.input.trim()) {
        setOut("");
        return setBad([]);
      }
      const { format } = await import("prettier/standalone");
      const mods = await Promise.all(lang.plugins.map((f) => f()));
      const plugins = mods.map((m) => ((m as { default?: Plugin }).default ?? m) as Plugin);
      try {
        const text = await format(s.input, {
          parser: lang.parser,
          plugins,
          printWidth: s.width,
          tabWidth: s.indent,
          useTabs: s.tabs,
          semi: s.semi,
          singleQuote: s.single,
        });
        if (!live) return;
        setOut(text);
        setBad([]);
      } catch (e) {
        if (!live) return;
        const err = e as Error & { loc?: { start?: { line: number; column: number } } };
        setOut("");
        setBad([
          {
            line: err.loc?.start?.line ?? 1,
            column: err.loc?.start?.column ?? 1,
            message: err.message.split("\n")[0]!.replace(/\s*\(\d+:\d+\)$/, ""),
          },
        ]);
      }
    }, 250);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [s, lang]);
  const isJs = ["js", "ts", "vue"].includes(s.lang);
  return (
    <div className="text-bench">
      <div className="param-strip">
        <Field label={k("language")}>
          {({ id }) => (
            <Select
              id={id}
              value={s.lang}
              onChange={(v) => set({ lang: v })}
              options={Object.entries(LANGS).map(([value, l]) => ({ value, label: l.label }))}
            />
          )}
        </Field>
        <Field label={t("p.indent")}>
          {({ id }) => (
            <Num id={id} value={s.indent} min={1} max={8} width={64} onChange={(v) => set({ indent: Math.trunc(v) })} />
          )}
        </Field>
        <Field label={k("width")}>
          {({ id }) => (
            <Num
              id={id}
              value={s.width}
              min={40}
              max={400}
              width={72}
              onChange={(v) => set({ width: Math.trunc(v) })}
            />
          )}
        </Field>
        <Field label={k("tabs")} inline>
          {({ id }) => <Switch checked={s.tabs} labelledBy={`${id}-l`} onChange={(v) => set({ tabs: v })} />}
        </Field>
        {isJs && (
          <Field label={k("semi")} inline>
            {({ id }) => <Switch checked={s.semi} labelledBy={`${id}-l`} onChange={(v) => set({ semi: v })} />}
          </Field>
        )}
        {isJs && (
          <Field label={k("single")} inline>
            {({ id }) => <Switch checked={s.single} labelledBy={`${id}-l`} onChange={(v) => set({ single: v })} />}
          </Field>
        )}
      </div>
      <div className="panes">
        <section className="pane">
          <header className="pane-head">
            <h3>{t("ui.input")}</h3>
          </header>
          <Suspense>
            <Editor
              value={s.input}
              onChange={(input) => set({ input })}
              lang={lang.editor}
              label={t("ui.input")}
              placeholder={t("ui.type_or_paste")}
              diagnostics={bad}
              autoFocus
            />
          </Suspense>
          {bad[0] && (
            <p className="diagnostics err-text" role="alert">
              {bad[0].line}:{bad[0].column} {bad[0].message}
            </p>
          )}
        </section>
        <section className="pane">
          <header className="pane-head">
            <h3>{t("ui.output")}</h3>
            <span className="grow" />
            {out && <CopyButton text={out}>{t("ui.copy")}</CopyButton>}
          </header>
          <Suspense>
            <Editor value={out} lang={lang.editor} label={t("ui.output")} />
          </Suspense>
        </section>
      </div>
    </div>
  );
}
