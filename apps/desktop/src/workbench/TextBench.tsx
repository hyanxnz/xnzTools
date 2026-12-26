import {
  ArrowsClockwise,
  ArrowsDownUp,
  ClipboardText,
  FloppyDisk,
  FolderOpen,
  TextAlignLeft,
  WarningCircle,
} from "@phosphor-icons/react";
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { patchBench, toast, toastError, useBench, useToolState } from "@/app/store";
import { bytes } from "@/lib/format";
import { errorText, t, tAny } from "@/lib/i18n";
import { call, ipc, toError } from "@/lib/ipc";
import type { AppError, Fact, TextOut, ToolSpec } from "@/lib/types";
import { Button, Callout, CopyButton, IconButton } from "@/ui";
import { ParamFields, PresetMenu } from "./ParamPanel";

const Editor = lazy(() => import("@/ui/Editor"));
const EMPTY: TextOut = { text: "", lang: null, facts: [], diagnostics: [] };
const EXT: Record<string, string> = {
  json: "json",
  xml: "xml",
  yaml: "yaml",
  toml: "toml",
  sql: "sql",
  markdown: "md",
  html: "html",
  csv: "csv",
};

export function Facts({ tool, facts, big }: { tool: string; facts: Fact[]; big?: boolean }) {
  if (!facts.length) return null;
  return (
    <dl className={`facts scroll ${big ? "big" : ""}`}>
      {facts.map((f, i) => (
        <div key={i} className="report-row">
          <dt className="dim">{tAny([`${tool}.f.${f.key}`, `fact.${f.key}`], f.key)}</dt>
          <dd className="selectable mono">{f.value}</dd>
          <CopyButton text={f.value} />
        </div>
      ))}
    </dl>
  );
}

/** The screen of every text tool: options on top, input and output side by side, updated as you type. */
export function TextBench({ spec }: { spec: ToolSpec }) {
  const { params, error } = useBench(spec.id);
  const [{ input }, setInput] = useToolState(spec.id, { input: "" });
  const [out, setOut] = useState<TextOut>(EMPTY);
  const [fail, setFail] = useState<AppError | null>(null);
  const [nonce, setNonce] = useState(0);
  const pane = useRef<HTMLDivElement>(null);
  const generator = !spec.takes_input;
  const key = JSON.stringify(params);

  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` stands for `params`, `nonce` asks for another draw
  useEffect(() => {
    let live = true;
    const timer = setTimeout(
      async () => {
        try {
          const r = await ipc.runText(spec.id, input, params);
          if (!live) return;
          setOut(r);
          setFail(null);
          if (error) patchBench(spec.id, { error: null });
        } catch (e) {
          if (!live) return;
          const err = toError(e);
          setOut(EMPTY);
          setFail(err.param ? null : err);
          patchBench(spec.id, { error: err });
        }
      },
      input.length > 200_000 ? 300 : 40,
    );
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [spec.id, input, key, nonce]);

  const open = async () => {
    const [f] = await ipc.pickFiles(["text"], false);
    if (f)
      await ipc
        .readText(f)
        .then((text) => setInput({ input: text }))
        .catch(toastError);
  };
  const paste = () =>
    call<{ text?: string }>("clipboard.read", {})
      .then((c) => c.text && setInput({ input: c.text }))
      .catch(toastError);
  const save = async () => {
    const path = await ipc.pickSave(`${spec.id.split(".")[1]}.${EXT[out.lang ?? ""] ?? "txt"}`);
    if (path) await ipc.saveText(path, out.text).then(() => toast(t("ui.saved")), toastError);
  };
  const factsOnly = !out.text && out.facts.length > 0;
  const required = error?.param && !error.detail.includes("unknown");

  return (
    <div className={`text-bench ${generator ? "generator" : ""}`}>
      {spec.params.length > 0 && (
        <div className="param-strip">
          <ParamFields
            spec={spec}
            values={params}
            onChange={(p) => patchBench(spec.id, { params: { ...params, ...p }, error: null })}
            error={error}
          />
          <div className="strip-end">
            <PresetMenu spec={spec} params={params} onApply={(p) => patchBench(spec.id, { params: p, error: null })} />
          </div>
        </div>
      )}
      <div className="panes">
        {!generator && (
          <section className="pane" ref={pane}>
            <header className="pane-head">
              <h3>{t("ui.input")}</h3>
              <span className="num faint grow" style={{ textAlign: "left" }}>
                {input ? bytes(new Blob([input]).size) : ""}
              </span>
              <IconButton small label={t("ui.paste")} icon={<ClipboardText size={15} />} onClick={paste} />
              <IconButton small label={t("ui.open_file")} icon={<FolderOpen size={15} />} onClick={open} />
              <IconButton
                small
                label={t("ui.use_output")}
                icon={<ArrowsDownUp size={15} />}
                disabled={!out.text}
                onClick={() => setInput({ input: out.text })}
              />
            </header>
            <Suspense>
              <Editor
                key={spec.id}
                value={input}
                onChange={(v) => setInput({ input: v })}
                lang={spec.id.split(".")[1]}
                label={t("ui.input")}
                placeholder={t("ui.type_or_paste")}
                diagnostics={out.diagnostics}
                autoFocus
              />
            </Suspense>
            {out.diagnostics.length > 0 && (
              <ul className="diagnostics scroll" aria-live="polite">
                {out.diagnostics.slice(0, 50).map((d) => (
                  <li key={`${d.line}:${d.column}:${d.message}`}>
                    <button
                      type="button"
                      className="menu-item"
                      onClick={() => import("@/ui/Editor").then((m) => m.jumpTo(pane.current, d))}
                    >
                      <WarningCircle size={14} color="var(--err)" />
                      <span className="num faint">
                        {d.line}:{d.column}
                      </span>
                      <span>{d.message}</span>
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </section>
        )}
        <section className="pane">
          <header className="pane-head">
            <h3>{t("ui.output")}</h3>
            <span className="grow" />
            {generator && (
              <Button small icon={<ArrowsClockwise size={14} />} onClick={() => setNonce(nonce + 1)}>
                {t("ui.generate_again")}
              </Button>
            )}
            {out.text && (
              <>
                <IconButton small label={t("ui.save_as")} icon={<FloppyDisk size={15} />} onClick={save} />
                <CopyButton text={out.text}>{t("ui.copy")}</CopyButton>
              </>
            )}
          </header>
          {fail ? (
            <div style={{ padding: 12 }}>
              <Callout tone="err" title={errorText(fail)}>
                <span className="selectable">{fail.detail}</span>
              </Callout>
            </div>
          ) : factsOnly ? (
            <Facts tool={spec.id} facts={out.facts} big />
          ) : out.text ? (
            <>
              <Suspense>
                <Editor key={spec.id} value={out.text} lang={out.lang} label={t("ui.output")} />
              </Suspense>
              <Facts tool={spec.id} facts={out.facts} />
            </>
          ) : (
            <p className="pane-empty faint">
              <TextAlignLeft size={18} />
              {required ? t("ui.fill_options") : t("ui.output_here")}
            </p>
          )}
        </section>
      </div>
    </div>
  );
}
