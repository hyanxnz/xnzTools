import { ArrowsLeftRight, PencilSimple } from "@phosphor-icons/react";
import { useMemo, useState } from "react";
import { useToolState } from "@/app/store";
import { percent } from "@/lib/format";
import { errorText, t } from "@/lib/i18n";
import { useCall } from "@/lib/useCall";
import { Button, Callout, CopyButton, Field, Segmented, Switch } from "@/ui";
import { Blank, Rows } from "@/workbench/Pieces";
import { TextPane } from "@/workbench/TextInput";
import type { TextDiffResult, TextDiffRow, TextDiffSide } from "./api/text";

const k = (s: string, a?: Record<string, string | number>) => t(`text.diff.s.${s}`, a);
type Item = TextDiffRow | { kind: "gap"; hidden: number };

/** Long stretches without changes become one line. */
export function fold(rows: TextDiffRow[], around = 3): Item[] {
  const near = new Uint8Array(rows.length);
  rows.forEach((r, i) => {
    if (r.kind !== "equal")
      for (let j = Math.max(0, i - around); j <= Math.min(rows.length - 1, i + around); j++) near[j] = 1;
  });
  const out: Item[] = [];
  for (let i = 0; i < rows.length; i++) {
    if (near[i]) {
      out.push(rows[i]!);
      continue;
    }
    let j = i;
    while (j < rows.length && !near[j]) j++;
    if (j - i > 1) out.push({ kind: "gap", hidden: j - i });
    else out.push(rows[i]!);
    i = j - 1;
  }
  return out;
}

const Side = ({ side, tone }: { side: TextDiffSide | null; tone: string }) => (
  <span className="diff-side" data-tone={side ? tone : "none"}>
    <span className="diff-no">{side?.line}</span>
    <span className="diff-text selectable">
      {side?.parts.map((p, i) => (p.changed ? <mark key={i}>{p.text}</mark> : p.text))}
    </span>
  </span>
);

export default function Diff() {
  const [s, set] = useToolState("text.diff", {
    input: "",
    b: "",
    editing: true,
    space: false,
    case: false,
    granularity: "word",
    all: false,
  });
  const a = s.input;
  const [open, setOpen] = useState(s.editing);
  const { data, error } = useCall<TextDiffResult>(
    "text.diff",
    a || s.b ? { a, b: s.b, ignore_whitespace: s.space, ignore_case: s.case, granularity: s.granularity } : null,
  );
  const items = useMemo(() => (data ? (s.all ? data.rows : fold(data.rows)) : []), [data, s.all]);
  const edit = (v: boolean) => {
    setOpen(v);
    set({ editing: v });
  };
  return (
    <div className="text-bench">
      <div className="param-strip">
        <Segmented
          label={k("detail")}
          value={s.granularity}
          onChange={(v) => set({ granularity: v })}
          options={["line", "word", "char"].map((v) => ({ value: v, label: k(v) }))}
        />
        <Field label={k("space")} inline>
          {({ id }) => <Switch checked={s.space} labelledBy={`${id}-l`} onChange={(v) => set({ space: v })} />}
        </Field>
        <Field label={k("case")} inline>
          {({ id }) => <Switch checked={s.case} labelledBy={`${id}-l`} onChange={(v) => set({ case: v })} />}
        </Field>
        <Field label={k("all")} inline>
          {({ id }) => <Switch checked={s.all} labelledBy={`${id}-l`} onChange={(v) => set({ all: v })} />}
        </Field>
        <span className="strip-end row">
          <Button small icon={<PencilSimple size={14} />} aria-pressed={open} onClick={() => edit(!open)}>
            {k("texts")}
          </Button>
          <Button small icon={<ArrowsLeftRight size={14} />} onClick={() => set({ input: s.b, b: a })}>
            {k("swap")}
          </Button>
          {data?.patch && <CopyButton text={data.patch}>{k("patch")}</CopyButton>}
        </span>
      </div>
      {open && (
        <div className="panes diff-inputs">
          <TextPane title={t("ui.before")} value={a} onChange={(v) => set({ input: v })} autoFocus />
          <TextPane title={t("ui.after")} value={s.b} onChange={(v) => set({ b: v })} />
        </div>
      )}
      <div className="diff-out">
        {error ? (
          <Callout tone="err" title={errorText(error)}>
            {error.detail}
          </Callout>
        ) : !data ? (
          <Blank title={k("empty")} />
        ) : data.identical ? (
          <Blank title={k("identical")}>{data.line_endings_differ ? k("endings") : undefined}</Blank>
        ) : (
          <>
            <div className="list-head" role="status">
              <span className="ok-text num">+{data.added}</span>
              <span className="err-text num">−{data.removed}</span>
              <span className="dim">{k("similar", { p: percent(data.similarity) })}</span>
              {data.line_endings_differ && <span className="dim">{k("endings")}</span>}
              {data.truncated && <span className="dim">{k("truncated")}</span>}
            </div>
            <Rows
              label={k("result")}
              className="diff-rows"
              height={20}
              items={items}
              row={(r) =>
                r.kind === "gap" ? (
                  <button type="button" className="diff-gap" onClick={() => set({ all: true })}>
                    {k("hidden", { n: r.hidden })}
                  </button>
                ) : (
                  <div className="diff-line mono">
                    <Side side={r.left} tone={r.kind === "equal" ? "equal" : "delete"} />
                    <Side side={r.right} tone={r.kind === "equal" ? "equal" : "insert"} />
                  </div>
                )
              }
            />
          </>
        )}
      </div>
    </div>
  );
}
