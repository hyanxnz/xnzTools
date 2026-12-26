import { useMemo } from "react";
import { patchBench, useBench, useToolState } from "@/app/store";
import { useTask } from "@/app/tasks";
import { bytes } from "@/lib/format";
import { getLang, t } from "@/lib/i18n";
import type { ToolSpec } from "@/lib/types";
import { Button, Field, Segmented } from "@/ui";
import { reveal } from "@/workbench/FileTable";
import { Blank, dateTime, entryOf, PathField, Rows, Working } from "@/workbench/Pieces";
import type { CompareFoldersProgress, CompareFoldersResult } from "./api/files";

const k = (s: string, a?: Record<string, string | number>) => t(`files.compare_folders.s.${s}`, a);
const STATES = ["different", "only_a", "only_b", "same"] as const;
type Status = (typeof STATES)[number];

export default function CompareFolders({ spec }: { spec: ToolSpec }) {
  const { files } = useBench(spec.id);
  const [{ by, show, result }, set] = useToolState("files.compare_folders", {
    by: "size_date",
    show: ["different", "only_a", "only_b"] as Status[],
    result: null as CompareFoldersResult | null,
  });
  const task = useTask<CompareFoldersProgress>("files.compare_folders");
  const [a, b] = [files[0]?.path ?? "", files[1]?.path ?? ""];
  const put = (i: number, path: string) => {
    const next = files.slice(0, 2);
    next[i === 1 && !next.length ? 0 : i] = entryOf(path, "folder");
    patchBench(spec.id, { files: next });
    set({ result: null });
  };
  const run = async () => {
    set({ result: null });
    const r = await task.run<CompareFoldersResult>("files.compare_folders", { a, b, by });
    if (r) set({ result: r });
  };
  const rows = useMemo(() => result?.entries.filter((e) => show.includes(e.status)) ?? [], [result, show]);
  const p = task.progress;
  const side = (size: number | null, at: number | null) =>
    size === null ? <span className="faint">–</span> : <span data-tip={dateTime(at, getLang())}>{bytes(size)}</span>;
  return (
    <div className="split rev">
      <div className="split-main flush">
        {task.running ? (
          <Working
            text={
              !p ? t("ui.working") : p.phase === "scan" ? t("ui.n_files", { n: p.files }) : `${p.done} / ${p.total}`
            }
            value={p?.phase === "compare" && p.total ? p.done / p.total : undefined}
            onCancel={task.cancel}
          />
        ) : !result ? (
          <Blank title={k(a && b ? "ready" : "choose")}>{k("hint")}</Blank>
        ) : (
          <>
            <div className="list-head" role="group" aria-label={t("ui.filter")}>
              {STATES.map((s) => (
                <Button
                  key={s}
                  small
                  aria-pressed={show.includes(s)}
                  onClick={() => set({ show: show.includes(s) ? show.filter((x) => x !== s) : [...show, s] })}
                >
                  {k(s)} <span className="num faint">{result.counts[s]}</span>
                </Button>
              ))}
            </div>
            {rows.length ? (
              <Rows
                label={k("list")}
                items={rows}
                row={(e) => (
                  <button
                    type="button"
                    className="diff-row"
                    data-status={e.status}
                    onClick={() => reveal(`${e.status === "only_b" ? b : a}\\${e.rel}`)}
                  >
                    <span className="mark" aria-hidden>
                      {{ different: "≠", only_a: "A", only_b: "B", same: "=" }[e.status]}
                    </span>
                    <span className="ellipsis grow">{e.rel}</span>
                    <span className="sr">{k(e.status)}</span>
                    <span className="num">{side(e.size_a, e.modified_a)}</span>
                    <span className="num">{side(e.size_b, e.modified_b)}</span>
                  </button>
                )}
              />
            ) : (
              <Blank
                title={k(result.counts.different + result.counts.only_a + result.counts.only_b ? "filtered" : "equal")}
              />
            )}
          </>
        )}
      </div>
      <div className="split-controls scroll">
        <PathField folder label={`${t("ui.folder")} A`} value={a} onChange={(p) => put(0, p)} />
        <PathField folder label={`${t("ui.folder")} B`} value={b} onChange={(p) => put(1, p)} />
        <Field label={k("by")} hint={k(by === "content" ? "by_content_hint" : "by_date_hint")}>
          {() => (
            <Segmented
              label={k("by")}
              value={by}
              options={[
                { value: "size_date", label: k("size_date") },
                { value: "content", label: k("content") },
              ]}
              onChange={(v) => set({ by: v, result: null })}
            />
          )}
        </Field>
        <Button variant="primary" disabled={!a || !b || task.running} onClick={run}>
          {k("run")}
        </Button>
      </div>
    </div>
  );
}
