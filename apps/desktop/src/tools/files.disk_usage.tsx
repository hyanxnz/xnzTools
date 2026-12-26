import { ArrowLeft, FolderOpen } from "@phosphor-icons/react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { patchBench, useBench, useToolState } from "@/app/store";
import { useTask } from "@/app/tasks";
import { bytes, percent } from "@/lib/format";
import { t } from "@/lib/i18n";
import { treemap } from "@/lib/treemap";
import type { ToolSpec } from "@/lib/types";
import { IconButton, Segmented } from "@/ui";
import { EmptyMat } from "@/workbench/FileBench";
import { reveal } from "@/workbench/FileTable";
import { baseName, dirName, entryOf, Rows, Working } from "@/workbench/Pieces";
import type { DiskUsageProgress, DiskUsageResult, UsageNode } from "./api/files";

const k = (s: string, a?: Record<string, string | number>) => t(`files.disk_usage.s.${s}`, a);
const HEAD = 20;

/** Folder contents drawn by size, two levels deep. */
function Map2({ node, onOpen }: { node: UsageNode; onOpen: (n: UsageNode) => void }) {
  const box = useRef<HTMLDivElement>(null);
  const [size, setSize] = useState({ w: 0, h: 0 });
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const o = new ResizeObserver(() => setSize({ w: el.clientWidth, h: el.clientHeight }));
    o.observe(el);
    return () => o.disconnect();
  }, []);
  const tiles = useMemo(() => {
    const lay = (n: UsageNode, x: number, y: number, w: number, h: number) => {
      const kids = (n.children ?? []).filter((c) => c.size > 0);
      const rest = n.rest?.size ?? 0;
      const boxes = treemap([...kids.map((c) => c.size), ...(rest ? [rest] : [])], { x, y, w, h });
      return boxes.map((b, i) => ({
        ...b,
        node: kids[i] as UsageNode | undefined,
        rest: i >= kids.length ? n.rest : undefined,
      }));
    };
    return lay(node, 0, 0, size.w, size.h).map((b) => ({
      ...b,
      inner:
        b.node?.children?.length && b.w > 60 && b.h > HEAD + 30
          ? lay(b.node, 0, HEAD, b.w - 1, b.h - HEAD - 1).filter((i) => i.w > 3 && i.h > 3)
          : [],
    }));
  }, [node, size]);
  const title = (n: UsageNode | undefined, rest?: UsageNode["rest"]) =>
    n ? `${n.name}  ${bytes(n.size)}` : rest ? `${k("others", { n: rest.items })}  ${bytes(rest.size)}` : "";
  return (
    <div ref={box} className="treemap">
      {tiles.map((b, i) => (
        <button
          key={b.node?.path ?? `rest${i}`}
          type="button"
          className="tile"
          data-file={b.node?.is_file || undefined}
          disabled={!b.node}
          style={{ left: b.x, top: b.y, width: b.w, height: b.h }}
          data-tip={title(b.node, b.rest)}
          aria-label={title(b.node, b.rest)}
          onClick={() => b.node && (b.node.is_file ? reveal(b.node.path) : onOpen(b.node))}
        >
          {b.w > 46 && b.h > 18 && (
            <span className="tile-name">
              <span className="ellipsis">{b.node?.name ?? k("others", { n: b.rest?.items ?? 0 })}</span>
              {b.w > 120 && <span className="num">{bytes(b.node?.size ?? b.rest?.size ?? 0)}</span>}
            </span>
          )}
          {b.inner.map((c, j) => (
            <span
              key={c.node?.path ?? `r${j}`}
              className="tile-in"
              data-file={c.node?.is_file || undefined}
              style={{ left: c.x, top: c.y, width: c.w, height: c.h }}
            >
              {c.w > 56 && c.h > 17 && <span className="ellipsis">{c.node?.name}</span>}
            </span>
          ))}
        </button>
      ))}
    </div>
  );
}

export default function DiskUsage({ spec }: { spec: ToolSpec }) {
  const { files } = useBench(spec.id);
  const root = files[0]?.path;
  const [{ result, at, tab }, set] = useToolState("files.disk_usage", {
    result: null as DiskUsageResult | null,
    at: "",
    tab: "files",
  });
  const task = useTask<DiskUsageProgress>("files.disk_usage");
  // biome-ignore lint/correctness/useExhaustiveDependencies: reads whenever another folder is opened
  useEffect(() => {
    if (!root || at === root) return;
    set({ at: root, result: null });
    void task.run<DiskUsageResult>("files.disk_usage", { path: root, depth: 3 }).then((r) => r && set({ result: r }));
  }, [root]);
  if (!root) return <EmptyMat spec={spec} />;
  const open = (path: string) => patchBench(spec.id, { files: [entryOf(path, "folder")] });
  const parent = dirName(root);
  const p = task.progress;
  const tree = result?.tree;
  return (
    <div className="split rev">
      <div className="split-main flush">
        <div className="list-head">
          <IconButton
            small
            label={k("up")}
            icon={<ArrowLeft size={14} />}
            disabled={!parent || parent === root || parent.endsWith(":") || task.running}
            onClick={() => open(parent)}
          />
          <span className="ellipsis" data-tip={root}>
            <strong>{baseName(root)}</strong> <span className="faint">{parent !== root && parent}</span>
          </span>
          <span className="grow" />
          {tree && (
            <span className="num dim">
              {bytes(tree.size)}, {t("ui.n_files", { n: tree.files })}
            </span>
          )}
          <IconButton
            small
            label={t("ui.show_in_folder")}
            icon={<FolderOpen size={14} />}
            onClick={() => reveal(root)}
          />
        </div>
        {task.running ? (
          <Working
            text={p ? `${t("ui.n_files", { n: p.files })}, ${bytes(p.bytes)}  ${baseName(p.path)}` : t("ui.working")}
            onCancel={task.cancel}
          />
        ) : (
          tree && <Map2 node={tree} onOpen={(n) => open(n.path)} />
        )}
        {result && (result.unreadable > 0 || result.cloud_only.files > 0) && (
          <footer className="bench-foot dim">
            {[
              result.unreadable > 0 && k("unreadable", { n: result.unreadable }),
              result.cloud_only.files > 0 &&
                k("cloud", { n: result.cloud_only.files, size: bytes(result.cloud_only.size) }),
            ]
              .filter(Boolean)
              .join(" ")}
          </footer>
        )}
      </div>
      <div className="split-controls tight">
        <Segmented
          label={k("largest")}
          value={tab}
          options={[
            { value: "files", label: k("largest") },
            { value: "types", label: k("types") },
          ]}
          onChange={(v) => set({ tab: v })}
        />
        {result && tab === "files" && (
          <Rows
            label={k("largest")}
            height={40}
            items={result.largest_files}
            row={(f) => (
              <button type="button" className="big-file" data-tip={f.path} onClick={() => reveal(f.path)}>
                <span className="stack grow" style={{ gap: 0 }}>
                  <span className="ellipsis">{baseName(f.path)}</span>
                  <span className="ellipsis faint tail">{dirName(f.path)}</span>
                </span>
                <span className="num">{bytes(f.size)}</span>
              </button>
            )}
          />
        )}
        {result && tab === "types" && (
          <Rows
            label={k("types")}
            height={34}
            items={result.by_extension}
            row={(e) => (
              <div className="type-row">
                <span className="grow ellipsis">{e.ext ? `.${e.ext}` : k("no_ext")}</span>
                <span className="faint num">{t("ui.n_files", { n: e.files })}</span>
                <span className="num">{bytes(e.size)}</span>
                <i style={{ width: percent(e.size / Math.max(1, result.tree.size)).replace(",", ".") }} />
              </div>
            )}
          />
        )}
      </div>
    </div>
  );
}
