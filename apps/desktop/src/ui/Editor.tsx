import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { json } from "@codemirror/lang-json";
import { markdown } from "@codemirror/lang-markdown";
import { sql } from "@codemirror/lang-sql";
import { xml } from "@codemirror/lang-xml";
import { yaml } from "@codemirror/lang-yaml";
import { bracketMatching, HighlightStyle, StreamLanguage, syntaxHighlighting } from "@codemirror/language";
import { toml } from "@codemirror/legacy-modes/mode/toml";
import { highlightSelectionMatches, search, searchKeymap } from "@codemirror/search";
import {
  Annotation,
  Compartment,
  EditorState,
  type Extension,
  RangeSetBuilder,
  StateEffect,
  StateField,
} from "@codemirror/state";
import {
  Decoration,
  type DecorationSet,
  drawSelection,
  EditorView,
  highlightActiveLine,
  highlightSpecialChars,
  placeholder as hint,
  keymap,
  lineNumbers,
} from "@codemirror/view";
import { tags as T } from "@lezer/highlight";
import { useEffect, useRef } from "react";
import type { Diagnostic } from "@/lib/types";

const LANGS: Record<string, () => Extension> = {
  json,
  xml,
  html: xml,
  svg: xml,
  yaml,
  sql,
  markdown,
  toml: () => StreamLanguage.define(toml),
};

const highlight = syntaxHighlighting(
  HighlightStyle.define([
    { tag: [T.propertyName, T.tagName, T.keyword, T.typeName], color: "var(--accent-text)" },
    { tag: [T.string, T.attributeValue], color: "var(--ok)" },
    { tag: [T.number, T.bool, T.null, T.atom], color: "var(--warn)" },
    { tag: [T.comment, T.meta], color: "var(--text-3)" },
    { tag: [T.heading, T.strong], fontWeight: "650" },
  ]),
);

const theme = EditorView.theme({
  "&": { height: "100%", fontSize: "12.5px", backgroundColor: "transparent", color: "var(--text)" },
  "&.cm-focused": { outline: "none" },
  ".cm-scroller": { fontFamily: "var(--mono)", lineHeight: "19px", overscrollBehavior: "contain" },
  ".cm-gutters": { backgroundColor: "transparent", color: "var(--text-3)", border: "none" },
  ".cm-lineNumbers .cm-gutterElement": { padding: "0 10px 0 12px", minWidth: "40px", opacity: "0.75" },
  ".cm-content": { padding: "8px 0", caretColor: "var(--accent)" },
  ".cm-line": { padding: "0 12px 0 2px" },
  ".cm-cursor": { borderLeft: "2px solid var(--accent)" },
  ".cm-activeLine": { backgroundColor: "var(--hover)" },
  "&:not(.cm-focused) .cm-activeLine": { backgroundColor: "transparent" },
  ".cm-selectionBackground, &.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground": {
    backgroundColor: "color-mix(in oklab, var(--accent) 32%, transparent)",
  },
  ".cm-placeholder": { color: "var(--text-3)", fontFamily: "var(--font)", fontSize: "13px" },
  ".cm-panels": { backgroundColor: "var(--raised)", color: "var(--text)" },
  ".cm-panels.cm-panels-top": { borderBottom: "1px solid var(--line)" },
  ".cm-textfield": { backgroundColor: "var(--well)", border: "1px solid var(--line-strong)", borderRadius: "4px" },
  ".cm-button": {
    backgroundImage: "none",
    backgroundColor: "transparent",
    border: "1px solid var(--line-strong)",
    borderRadius: "4px",
  },
  ".cm-searchMatch": { backgroundColor: "color-mix(in oklab, var(--accent) 30%, transparent)" },
  ".cm-bad": { textDecoration: "underline wavy var(--err)", textUnderlineOffset: "3px" },
  ".cm-bad-line": { backgroundColor: "color-mix(in oklab, var(--err) 14%, transparent)" },
});

/** Marks edits that came from the outside, which must not echo back through `onChange`. */
const external = Annotation.define<boolean>();

const setMarks = StateEffect.define<{ from: number; to: number; class: string }[]>();
const marks = StateField.define<DecorationSet>({
  create: () => Decoration.none,
  update(deco, tr) {
    let d = deco.map(tr.changes);
    for (const e of tr.effects)
      if (e.is(setMarks)) {
        const b = new RangeSetBuilder<Decoration>();
        for (const m of [...e.value].sort((a, z) => a.from - z.from || a.to - z.to))
          if (m.to > m.from && m.to <= tr.state.doc.length) b.add(m.from, m.to, Decoration.mark({ class: m.class }));
        d = b.finish();
      }
    return d;
  },
  provide: (f) => EditorView.decorations.from(f),
});

export interface Mark {
  from: number;
  to: number;
  class: string;
}

interface Props {
  value: string;
  onChange?: (v: string) => void;
  lang?: string | null;
  label: string;
  placeholder?: string;
  diagnostics?: Diagnostic[];
  /** Highlighted ranges, in UTF-16 offsets. */
  marks?: Mark[];
  autoFocus?: boolean;
  wrap?: boolean;
}

/** CodeMirror with our look. Read-only when `onChange` is absent. */
export default function Editor({
  value,
  onChange,
  lang,
  label,
  placeholder,
  diagnostics,
  marks: ranges,
  autoFocus,
  wrap = true,
}: Props) {
  const host = useRef<HTMLDivElement>(null);
  const view = useRef<EditorView>(null);
  const change = useRef(onChange);
  change.current = onChange;
  const conf = useRef({ lang: new Compartment(), wrap: new Compartment() });
  const readOnly = !onChange;

  // biome-ignore lint/correctness/useExhaustiveDependencies: created once; the effects below keep it in sync
  useEffect(() => {
    const v = new EditorView({
      parent: host.current as HTMLDivElement,
      state: EditorState.create({
        doc: value,
        extensions: [
          lineNumbers(),
          highlightSpecialChars(),
          history(),
          drawSelection(),
          bracketMatching(),
          highlightActiveLine(),
          highlightSelectionMatches(),
          search({ top: true }),
          // Tab moves focus out of the editor unless there is something to indent.
          keymap.of([...defaultKeymap, ...historyKeymap, ...searchKeymap, ...(readOnly ? [] : [indentWithTab])]),
          highlight,
          theme,
          marks,
          conf.current.lang.of(lang && LANGS[lang] ? LANGS[lang]() : []),
          conf.current.wrap.of(wrap ? EditorView.lineWrapping : []),
          EditorView.contentAttributes.of({ "aria-label": label, spellcheck: "false" }),
          readOnly ? [EditorState.readOnly.of(true)] : [],
          placeholder ? hint(placeholder) : [],
          EditorView.updateListener.of((u) => {
            if (u.docChanged && !u.transactions.some((tr) => tr.annotation(external)))
              change.current?.(u.state.doc.toString());
          }),
        ],
      }),
    });
    view.current = v;
    if (autoFocus) v.focus();
    return () => v.destroy();
  }, []);

  useEffect(() => {
    const v = view.current;
    if (!v || v.state.doc.toString() === value) return;
    v.dispatch({ changes: { from: 0, to: v.state.doc.length, insert: value }, annotations: external.of(true) });
  }, [value]);
  useEffect(() => {
    view.current?.dispatch({ effects: conf.current.lang.reconfigure(lang && LANGS[lang] ? LANGS[lang]() : []) });
  }, [lang]);
  useEffect(() => {
    view.current?.dispatch({ effects: conf.current.wrap.reconfigure(wrap ? EditorView.lineWrapping : []) });
  }, [wrap]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new text drops the marks, so they are set again
  useEffect(() => {
    const v = view.current;
    if (!v) return;
    const list: Mark[] = [...(ranges ?? [])];
    for (const d of diagnostics ?? []) {
      if (d.line < 1 || d.line > v.state.doc.lines) continue;
      const line = v.state.doc.line(d.line);
      const at = Math.min(line.to, line.from + Math.max(0, d.column - 1));
      const end = Math.min(line.to, at + 1);
      list.push(
        end > at
          ? { from: at, to: end, class: "cm-bad" }
          : { from: Math.max(line.from, at - 1), to: at, class: "cm-bad" },
      );
    }
    v.dispatch({ effects: setMarks.of(list) });
  }, [diagnostics, ranges, value]);

  return <div ref={host} className="editor" data-readonly={readOnly || undefined} />;
}

/** Moves the caret of the first editor under `root` to a diagnostic. */
export function jumpTo(root: HTMLElement | null, d: Diagnostic) {
  const dom = root?.querySelector<HTMLElement>(".cm-editor");
  const v = dom && EditorView.findFromDOM(dom);
  if (!v) return;
  const line = v.state.doc.line(Math.min(Math.max(1, d.line), v.state.doc.lines));
  const pos = Math.min(line.to, line.from + Math.max(0, d.column - 1));
  v.dispatch({ selection: { anchor: pos }, scrollIntoView: true });
  v.focus();
}
