import { FolderOpen, Trash } from "@phosphor-icons/react";
import { useEffect, useMemo, useState } from "react";
import { patchBench, toast, useBench, useToolState } from "@/app/store";
import { useTask } from "@/app/tasks";
import { t } from "@/lib/i18n";
import type { ToolSpec } from "@/lib/types";
import { Button, Dialog, IconButton } from "@/ui";
import { EmptyMat } from "@/workbench/FileBench";
import { reveal } from "@/workbench/FileTable";
import { Blank, Check, entryOf, PathField, Rows, relative, Working } from "@/workbench/Pieces";
import type { EmptyProgress, EmptyResult, TrashResult } from "./api/files";

const k = (s: string, a?: Record<string, string | number>) => t(`files.empty.s.${s}`, a);

export default function Empty({ spec }: { spec: ToolSpec }) {
  const { files } = useBench(spec.id);
  const root = files[0]?.path;
  const [{ result, at, marked }, set] = useToolState("files.empty", {
    result: null as EmptyResult | null,
    at: "",
    marked: [] as string[],
  });
  const task = useTask<EmptyProgress>("files.empty");
  const [asking, setAsking] = useState(false);
  const scan = (path: string) => {
    set({ at: path, result: null, marked: [] });
    // Empty files can matter (locks, markers), so only folders start out marked.
    void task
      .run<EmptyResult>("files.empty", { path })
      .then((r) => r && set({ result: r, marked: r.folders.map((f) => f.path) }));
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: looks whenever another folder is chosen
  useEffect(() => {
    if (root && at !== root) scan(root);
  }, [root]);
  const chosen = useMemo(() => new Set(marked), [marked]);
  if (!root) return <EmptyMat spec={spec} />;
  const rows = [
    ...(result?.folders.length
      ? [{ head: k("folders", { n: result.folders.length }), paths: result.folders.map((f) => f.path) }]
      : []),
    ...(result?.folders.map((f) => ({ path: f.path, inside: f.folders_inside })) ?? []),
    ...(result?.files.length ? [{ head: k("files", { n: result.files.length }), paths: result.files }] : []),
    ...(result?.files.map((path) => ({ path, inside: 0 })) ?? []),
  ] as { head?: string; paths?: string[]; path?: string; inside?: number }[];
  const mark = (paths: string[], on: boolean) => {
    const p = new Set(paths);
    set({ marked: on ? [...new Set([...marked, ...paths])] : marked.filter((x) => !p.has(x)) });
  };
  const trash = async () => {
    setAsking(false);
    const r = await task.run<TrashResult>("files.trash", { paths: marked, only_if_empty: true });
    if (!r) return;
    toast(
      k("trashed", { n: r.trashed.length }) +
        (r.skipped.length ? ` ${t("ui.n_skipped", { n: r.skipped.length })}` : ""),
    );
    scan(root);
  };
  return (
    <div className="split rev">
      <div className="split-main flush">
        {task.running ? (
          <Working
            text={task.progress?.files ? t("ui.n_files", { n: task.progress.files }) : t("ui.working")}
            onCancel={task.cancel}
          />
        ) : result && !rows.length ? (
          <Blank title={k("none")}>{k("scanned", { n: result.scanned })}</Blank>
        ) : (
          <Rows
            label={k("list")}
            items={rows}
            row={(r) =>
              r.paths ? (
                <div className="group-row">
                  <Check
                    checked={r.paths.every((p) => chosen.has(p))}
                    label={r.head ?? ""}
                    onChange={(v) => mark(r.paths!, v)}
                  />
                  <span className="grow">{r.head}</span>
                </div>
              ) : (
                <div className="dup-row">
                  <Check checked={chosen.has(r.path!)} label={r.path!} onChange={(v) => mark([r.path!], v)} />
                  <span className="ellipsis grow">
                    {relative(r.path!, root)}{" "}
                    {!!r.inside && <span className="faint">{k("inside", { n: r.inside })}</span>}
                  </span>
                  <IconButton
                    small
                    label={t("ui.show_in_folder")}
                    icon={<FolderOpen size={13} />}
                    onClick={() => reveal(r.path!)}
                  />
                </div>
              )
            }
          />
        )}
        <footer className="bench-foot">
          <span className="grow dim">{result && rows.length > 0 && k("marked", { n: marked.length })}</span>
          <Button
            variant="danger"
            icon={<Trash size={15} />}
            disabled={!marked.length || task.running}
            onClick={() => setAsking(true)}
          >
            {k("trash")}
          </Button>
        </footer>
      </div>
      <div className="split-controls scroll">
        <PathField
          folder
          label={t("ui.folder")}
          value={root}
          onChange={(path) => patchBench(spec.id, { files: [entryOf(path, "folder")] })}
        />
        <Button disabled={task.running} onClick={() => scan(root)}>
          {k("again")}
        </Button>
        <p className="field-hint">{k("hint")}</p>
      </div>
      {asking && (
        <Dialog title={k("confirm_title", { n: marked.length })} onClose={() => setAsking(false)}>
          <p className="dim">{k("confirm")}</p>
          <div className="dialog-foot">
            <Button onClick={() => setAsking(false)}>{t("ui.cancel")}</Button>
            <Button variant="danger" onClick={trash}>
              {k("trash")}
            </Button>
          </div>
        </Dialog>
      )}
    </div>
  );
}
