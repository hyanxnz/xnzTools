import { CheckCircle, NotEquals } from "@phosphor-icons/react";
import { useEffect } from "react";
import { patchBench, useBench, useToolState } from "@/app/store";
import { useTask } from "@/app/tasks";
import { bytes } from "@/lib/format";
import { getLang, t } from "@/lib/i18n";
import type { ToolSpec } from "@/lib/types";
import { Blank, entryOf, PathField, Working } from "@/workbench/Pieces";
import { Split, Values } from "@/workbench/Screen";
import type { CompareProgress, CompareResult } from "./api/files";

const k = (s: string, a?: Record<string, string | number>) => t(`files.compare.s.${s}`, a);

/** The bytes of both sides around the first difference, the ones that differ marked. */
function Hex({ context }: { context: NonNullable<CompareResult["context"]> }) {
  const split = (s: string): string[] => s.replace(/\s/g, "").match(/../g) ?? [];
  const [a, b] = [split(context.a), split(context.b)];
  const lines = Array.from({ length: Math.ceil(Math.max(a.length, b.length) / 16) }, (_, i) => i * 16);
  const cells = (mine: string[], other: string[], at: number) =>
    Array.from({ length: 16 }, (_, i) => (
      <span key={i} data-differs={mine[at + i] !== other[at + i] || undefined}>
        {mine[at + i] ?? "  "}
      </span>
    ));
  return (
    <div className="hex mono selectable">
      {lines.map((at) => (
        <div key={at} className="hex-line">
          <span className="faint">{(context.offset + at).toString(16).padStart(8, "0")}</span>
          <span className="bytes">{cells(a, b, at)}</span>
          <span className="bytes">{cells(b, a, at)}</span>
        </div>
      ))}
    </div>
  );
}

export default function Compare({ spec }: { spec: ToolSpec }) {
  const { files } = useBench(spec.id);
  const [{ result, of }, set] = useToolState("files.compare", { result: null as CompareResult | null, of: "" });
  const task = useTask<CompareProgress>("files.compare");
  const [a, b] = [files[0]?.path ?? "", files[1]?.path ?? ""];
  const key = `${a}|${b}`;
  // biome-ignore lint/correctness/useExhaustiveDependencies: compares as soon as there are two files
  useEffect(() => {
    if (!a || !b || of === key) return;
    set({ result: null, of: key });
    void task.run<CompareResult>("files.compare", { a, b }).then((r) => r && set({ result: r }));
  }, [key]);
  const put = (i: number, path: string) => {
    const next = files.slice(0, 2);
    next[i === 1 && !next.length ? 0 : i] = entryOf(path);
    patchBench(spec.id, { files: next });
  };
  const p = task.progress;
  return (
    <Split
      controls={
        <>
          <PathField label={`${k("file")} A`} value={a} onChange={(x) => put(0, x)} />
          <PathField label={`${k("file")} B`} value={b} onChange={(x) => put(1, x)} />
        </>
      }
    >
      {task.running ? (
        <Working
          text={p ? `${bytes(p.done)} / ${bytes(p.total)}` : t("ui.working")}
          value={p ? p.done / Math.max(1, p.total) : undefined}
          onCancel={task.cancel}
        />
      ) : !result ? (
        <Blank title={k("choose")}>{k("hint")}</Blank>
      ) : (
        <>
          <h2 className="verdict">
            {result.identical ? (
              <CheckCircle size={22} color="var(--ok)" />
            ) : (
              <NotEquals size={22} color="var(--err)" />
            )}
            {k(result.same_file ? "same_file" : result.identical ? "identical" : "different")}
          </h2>
          <Values
            rows={[
              {
                label: k("size"),
                value:
                  result.size_a === result.size_b
                    ? bytes(result.size_a)
                    : `${bytes(result.size_a)} / ${bytes(result.size_b)}`,
              },
              ...(result.first_difference === null
                ? []
                : [
                    {
                      label: k("first"),
                      value: k("byte", { n: result.first_difference.toLocaleString(getLang()) }),
                      copy: String(result.first_difference),
                    },
                  ]),
              { label: result.identical ? "SHA-256" : "SHA-256 A", value: result.sha256_a },
              ...(result.identical ? [] : [{ label: "SHA-256 B", value: result.sha256_b }]),
            ]}
          />
          {result.context && <Hex context={result.context} />}
        </>
      )}
    </Split>
  );
}
