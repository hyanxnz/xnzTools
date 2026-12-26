import { ArrowDown, ArrowUp } from "@phosphor-icons/react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useMemo, useRef, useState } from "react";
import { useToolState } from "@/app/store";
import { errorText, getLang, t } from "@/lib/i18n";
import { useCall } from "@/lib/useCall";
import { Callout, CopyButton, Field, Select, Switch } from "@/ui";
import { TextPane } from "@/workbench/TextInput";
import type { TextCsvResult } from "./api/text";

const k = (s: string, a?: Record<string, string | number>) => t(`dev.csv.s.${s}`, a);
const MAX = 100_000;

/** Numbers compare as numbers, accepting `1.234,5` and `1,234.5`; everything else as text. */
export function compareCells(a: string, b: string, numeric: boolean): number {
  if (!a || !b) return a ? -1 : b ? 1 : 0;
  if (numeric) {
    const n = (s: string) => {
      const clean = s.replace(/[^\d.,eE+-]/g, "");
      const comma = clean.lastIndexOf(",") > clean.lastIndexOf(".");
      return Number(comma ? clean.replace(/\./g, "").replace(",", ".") : clean.replace(/,/g, ""));
    };
    const d = n(a) - n(b);
    if (!Number.isNaN(d)) return d;
  }
  return a.localeCompare(b, getLang(), { numeric: true });
}

function Grid({ data }: { data: TextCsvResult }) {
  const [sort, setSort] = useState<{ col: number; dir: 1 | -1 } | null>(null);
  const [query, setQuery] = useState("");
  const box = useRef<HTMLDivElement>(null);
  const rows = useMemo(() => {
    const q = query.trim().toLowerCase();
    let list = data.rows.map((r, i) => ({ r, i }));
    if (q) list = list.filter(({ r }) => r.some((c) => c.toLowerCase().includes(q)));
    if (sort) {
      const numeric = ["integer", "number"].includes(data.column_types[sort.col] ?? "");
      list.sort((x, y) => compareCells(x.r[sort.col] ?? "", y.r[sort.col] ?? "", numeric) * sort.dir);
    }
    return list;
  }, [data, sort, query]);
  const cols = Math.max(data.headers.length, data.column_types.length);
  const widths = useMemo(
    () =>
      Array.from({ length: cols }, (_, c) =>
        Math.min(
          320,
          Math.max(
            70,
            24 + 7.6 * Math.max(data.headers[c]?.length ?? 0, ...data.rows.slice(0, 200).map((r) => r[c]?.length ?? 0)),
          ),
        ),
      ),
    [data, cols],
  );
  const v = useVirtualizer({
    count: rows.length,
    getScrollElement: () => box.current,
    estimateSize: () => 28,
    overscan: 12,
  });
  const columns = `56px ${widths.map((w) => `${w}px`).join(" ")}`;
  const uneven = useMemo(() => new Set(data.uneven_rows), [data]);
  const tsv = () =>
    [data.headers, ...rows.map((x) => x.r)]
      .map((r) => r.map((c) => c.replace(/[\t\r\n]+/g, " ")).join("\t"))
      .join("\n");
  return (
    <section className="pane">
      <header className="pane-head">
        <h3>{k("table")}</h3>
        <span className="dim">{k("n_rows", { n: data.total_rows })}</span>
        <span className="grow" />
        <input
          className="input"
          style={{ width: 170, height: 24 }}
          value={query}
          placeholder={t("ui.filter")}
          aria-label={t("ui.filter")}
          onChange={(e) => setQuery(e.target.value)}
        />
        <CopyButton text={tsv}>{k("copy_table")}</CopyButton>
      </header>
      {data.uneven_rows.length > 0 && (
        <p className="diagnostics err-text">
          {k("uneven", { n: data.uneven_rows.length, first: data.uneven_rows[0]! })}
        </p>
      )}
      <div ref={box} className="grid-box scroll" role="table" aria-rowcount={rows.length}>
        <div className="grid-head" role="row" style={{ gridTemplateColumns: columns }}>
          <span />
          {widths.map((_, c) => (
            <button
              key={c}
              type="button"
              role="columnheader"
              aria-sort={sort?.col === c ? (sort.dir === 1 ? "ascending" : "descending") : "none"}
              data-tip={t(`dev.csv.r.${data.column_types[c] ?? "text"}`)}
              onClick={() =>
                setSort(sort?.col !== c ? { col: c, dir: 1 } : sort.dir === 1 ? { col: c, dir: -1 } : null)
              }
            >
              <span className="ellipsis">{data.headers[c] || c + 1}</span>
              {sort?.col === c && (sort.dir === 1 ? <ArrowUp size={11} /> : <ArrowDown size={11} />)}
            </button>
          ))}
        </div>
        <div style={{ height: v.getTotalSize(), position: "relative" }}>
          {v.getVirtualItems().map((it) => {
            const { r, i } = rows[it.index]!;
            return (
              <div
                key={it.key}
                role="row"
                className="grid-row"
                data-uneven={uneven.has(i + 1) || undefined}
                style={{ gridTemplateColumns: columns, transform: `translateY(${it.start}px)` }}
              >
                <span className="faint num">{i + 1}</span>
                {widths.map((_, c) => (
                  <span
                    key={c}
                    role="cell"
                    className="ellipsis selectable"
                    data-num={["integer", "number"].includes(data.column_types[c] ?? "") || undefined}
                    title={r[c]}
                  >
                    {r[c]}
                  </span>
                ))}
              </div>
            );
          })}
        </div>
      </div>
    </section>
  );
}

export default function Csv() {
  const [{ text, delimiter, header }, set] = useToolState("dev.csv", {
    text: "",
    delimiter: "",
    header: null as boolean | null,
  });
  const { data, error } = useCall<TextCsvResult>(
    "text.csv",
    text.trim() ? { text, delimiter: delimiter || undefined, has_header: header ?? undefined, max_rows: MAX } : null,
    200,
  );
  const names: Record<string, string> = { ",": k("comma"), ";": k("semicolon"), "\t": k("tab"), "|": k("bar") };
  return (
    <div className="text-bench">
      <div className="param-strip">
        <Field label={t("p.separator")}>
          {({ id }) => (
            <Select
              id={id}
              value={delimiter}
              options={[
                {
                  value: "",
                  label: data ? k("detected", { name: names[data.delimiter] ?? data.delimiter }) : t("o.auto"),
                },
                ...Object.entries(names).map(([value, label]) => ({ value, label })),
              ]}
              onChange={(v) => set({ delimiter: v })}
            />
          )}
        </Field>
        <Field label={k("header")} inline>
          {({ id }) => (
            <Switch
              checked={header ?? data?.has_header ?? true}
              labelledBy={`${id}-l`}
              onChange={(v) => set({ header: v })}
            />
          )}
        </Field>
      </div>
      <div className="panes csv">
        <TextPane title="CSV" value={text} onChange={(v) => set({ text: v })} autoFocus />
        {error ? (
          <div style={{ padding: 16 }}>
            <Callout tone="err" title={errorText(error)}>
              {error.detail}
            </Callout>
          </div>
        ) : (
          data && <Grid key={`${data.delimiter}${data.headers.length}`} data={data} />
        )}
      </div>
    </div>
  );
}
