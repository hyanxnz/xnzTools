import { FolderOpen, FolderPlus, MagnifyingGlass, Trash, X } from "@phosphor-icons/react";
import { useMemo, useState } from "react";
import { addFiles, patchBench, toast, useBench, useToolState } from "@/app/store";
import { useTask } from "@/app/tasks";
import { bytes, parseSize } from "@/lib/format";
import { getLang, t } from "@/lib/i18n";
import { ipc } from "@/lib/ipc";
import type { ToolSpec } from "@/lib/types";
import { Button, Dialog, Field, IconButton, Menu } from "@/ui";
import { EmptyMat } from "@/workbench/FileBench";
import { reveal } from "@/workbench/FileTable";
import { Blank, baseName, Check, dateTime, dirName, Rows, Working } from "@/workbench/Pieces";
import type { DuplicateGroup, DuplicatesProgress, DuplicatesResult, TrashProgress, TrashResult } from "./api/files";

const k = (s: string, a?: Record<string, string | number>) => t(`files.duplicates.s.${s}`, a);
type Row = { group: DuplicateGroup; file?: DuplicateGroup["files"][number] };

/** Everything but one copy of each group, chosen by a rule. */
export function pick(groups: DuplicateGroup[], keep: "newest" | "oldest" | "shortest"): string[] {
  return groups.flatMap((g) => {
    const by = [...g.files].sort((a, b) =>
      keep === "newest"
        ? (b.modified ?? 0) - (a.modified ?? 0)
        : keep === "oldest"
          ? (a.modified ?? Infinity) - (b.modified ?? Infinity)
          : a.path.length - b.path.length,
    );
    return by.slice(1).map((f) => f.path);
  });
}

export default function Duplicates({ spec }: { spec: ToolSpec }) {
  const { files: roots } = useBench(spec.id);
  const [{ result, marked, min, skip }, set] = useToolState("files.duplicates", {
    result: null as DuplicatesResult | null,
    marked: [] as string[],
    min: "",
    skip: "node_modules, .git",
  });
  const task = useTask<DuplicatesProgress | TrashProgress>("files.duplicates");
  const [asking, setAsking] = useState(false);
  const chosen = useMemo(() => new Set(marked), [marked]);
  const rows = useMemo<Row[]>(
    () => result?.groups.flatMap((g) => [{ group: g }, ...g.files.map((file) => ({ group: g, file }))]) ?? [],
    [result],
  );
  const freed = useMemo(
    () => result?.groups.reduce((n, g) => n + g.size * g.files.filter((f) => chosen.has(f.path)).length, 0) ?? 0,
    [result, chosen],
  );
  const list = (s: string) =>
    s
      .split(",")
      .map((x) => x.trim())
      .filter(Boolean);

  const scan = async () => {
    set({ result: null, marked: [] });
    const r = await task.run<DuplicatesResult>("files.duplicates", {
      paths: roots.map((f) => f.path),
      min_size: parseSize(min) ?? 1,
      exclude_patterns: list(skip),
    });
    if (r) set({ result: r });
  };
  const trash = async () => {
    setAsking(false);
    if (!result) return;
    const groups = result.groups.filter((g) => g.files.some((f) => chosen.has(f.path)));
    const r = await task.run<TrashResult>("files.trash", { paths: marked, keep_check: groups });
    if (!r) return;
    const gone = new Set(r.trashed);
    const left = result.groups
      .map((g) => ({ ...g, files: g.files.filter((f) => !gone.has(f.path)) }))
      .filter((g) => g.files.length > 1);
    set({
      result: {
        ...result,
        groups: left,
        total_groups: result.total_groups - (result.groups.length - left.length),
        wasted_bytes: Math.max(0, result.wasted_bytes - r.freed_bytes),
      },
      marked: r.skipped.map((s) => s.path),
    });
    toast(
      k("trashed", { n: r.trashed.length, size: bytes(r.freed_bytes) }) +
        (r.skipped.length
          ? ` ${t("ui.n_skipped", { n: r.skipped.length })}: ${t(`files.reason.${r.skipped[0]!.reason}`)}`
          : ""),
      r.skipped.length ? { tone: "err" } : {},
    );
  };
  const toggle = (path: string, on: boolean) =>
    set({ marked: on ? [...marked, path] : marked.filter((p) => p !== path) });

  if (!roots.length) return <EmptyMat spec={spec} />;
  const p = task.progress;
  const working = !p
    ? t("ui.working")
    : "phase" in p
      ? p.phase === "scan"
        ? k("scanning", { n: p.files })
        : k("comparing", { n: p.done, total: p.total })
      : `${p.done} / ${p.total}`;
  return (
    <div className="split rev">
      <div className="split-main flush">
        {result && (
          <div className="list-head">
            <span className="dim">
              {result.groups.length ? (
                <>
                  <strong>{bytes(result.wasted_bytes)}</strong> {k("in_groups", { n: result.total_groups })}
                </>
              ) : (
                k("scanned", { n: result.scanned })
              )}
            </span>
            <span className="grow" />
            {result.groups.length > 0 && (
              <Menu
                label={k("select")}
                items={[
                  { label: k("keep_newest"), onClick: () => set({ marked: pick(result.groups, "newest") }) },
                  { label: k("keep_oldest"), onClick: () => set({ marked: pick(result.groups, "oldest") }) },
                  { label: k("keep_shortest"), onClick: () => set({ marked: pick(result.groups, "shortest") }) },
                  { label: k("select_none"), separator: true, onClick: () => set({ marked: [] }) },
                ]}
              >
                {k("select")}
              </Menu>
            )}
          </div>
        )}
        {task.running ? (
          <Working
            text={working}
            value={p && "done" in p && p.total ? p.done / p.total : undefined}
            onCancel={task.cancel}
          />
        ) : !result ? (
          <Blank title={k("ready")}>{k("ready_hint")}</Blank>
        ) : !rows.length ? (
          <Blank title={k("none")} />
        ) : (
          <Rows
            label={k("groups")}
            items={rows}
            row={({ group, file }) => {
              if (!file)
                return (
                  <div className="group-row">
                    <span className="grow ellipsis">{baseName(group.files[0]!.path)}</span>
                    <span className="num dim">
                      {group.files.length} × {bytes(group.size)}
                    </span>
                  </div>
                );
              const on = chosen.has(file.path);
              // The last copy left can't be marked.
              const last = !on && group.files.filter((f) => !chosen.has(f.path)).length === 1;
              return (
                <div className="dup-row" data-marked={on || undefined}>
                  <Check checked={on} disabled={last} label={file.path} onChange={(v) => toggle(file.path, v)} />
                  <span className="ellipsis grow">
                    {baseName(file.path)} <span className="faint tail ellipsis grow">{dirName(file.path)}</span>
                  </span>
                  <span className="num faint">{dateTime(file.modified, getLang())}</span>
                  <IconButton
                    small
                    label={t("ui.show_in_folder")}
                    icon={<FolderOpen size={13} />}
                    onClick={() => reveal(file.path)}
                  />
                </div>
              );
            }}
          />
        )}
        {result && (result.groups.length > 0 || result.skipped_count > 0) && !task.running && (
          <footer className="bench-foot">
            <span className="dim grow">
              {marked.length ? k("marked", { n: marked.length, size: bytes(freed) }) : k("mark_hint")}
              {result.skipped_count > 0 && (
                <span className="faint"> {t("ui.n_skipped", { n: result.skipped_count })}</span>
              )}
            </span>
            <Button
              variant="danger"
              icon={<Trash size={15} />}
              disabled={!marked.length}
              onClick={() => setAsking(true)}
            >
              {k("trash")}
            </Button>
          </footer>
        )}
      </div>
      <div className="split-controls scroll">
        <span className="field-label">{k("where")}</span>
        <ul className="path-list">
          {roots.map((r) => (
            <li key={r.path} className="row" data-tip={r.path}>
              <span className="grow ellipsis">{r.name}</span>
              <IconButton
                small
                label={t("ui.remove_from_list")}
                icon={<X size={12} />}
                disabled={task.running}
                onClick={() => patchBench(spec.id, { files: roots.filter((x) => x !== r) })}
              />
            </li>
          ))}
        </ul>
        <Button
          small
          icon={<FolderPlus size={14} />}
          disabled={task.running}
          onClick={async () => {
            const d = await ipc.pickFolder();
            if (d) await addFiles(spec.id, [d]);
          }}
        >
          {k("add_folder")}
        </Button>
        <Field label={k("min_size")}>
          {({ id }) => (
            <input
              id={id}
              className="input"
              value={min}
              placeholder="100 kB"
              aria-invalid={!!min.trim() && parseSize(min) === null}
              onChange={(e) => set({ min: e.target.value })}
            />
          )}
        </Field>
        <Field label={k("ignore")} hint={k("ignore_hint")}>
          {({ id }) => (
            <input
              id={id}
              className="input"
              spellCheck={false}
              value={skip}
              onChange={(e) => set({ skip: e.target.value })}
            />
          )}
        </Field>
        <Button
          variant={result ? "default" : "primary"}
          icon={<MagnifyingGlass size={15} />}
          disabled={task.running}
          onClick={scan}
        >
          {k("scan")}
        </Button>
      </div>
      {asking && (
        <Dialog title={k("confirm_title", { n: marked.length })} onClose={() => setAsking(false)}>
          <p className="dim">{k("confirm", { size: bytes(freed) })}</p>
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
