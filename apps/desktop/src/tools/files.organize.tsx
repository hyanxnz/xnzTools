import { ArrowCounterClockwise } from "@phosphor-icons/react";
import { useEffect, useMemo, useState } from "react";
import { patchBench, toast, toastError, useBench, useToolState } from "@/app/store";
import { bytes } from "@/lib/format";
import { t } from "@/lib/i18n";
import { call } from "@/lib/ipc";
import type { ToolSpec } from "@/lib/types";
import { Button, Field, Segmented, Select, Switch } from "@/ui";
import { EmptyMat } from "@/workbench/FileBench";
import { Blank, baseName, Check, dirName, entryOf, PathField, Rows, relative, Working } from "@/workbench/Pieces";
import type { OrganizeApplyResult, OrganizeLabel, OrganizePlanResult, UndoMovesResult } from "./api/files";

const k = (s: string, a?: Record<string, string | number>) => t(`files.organize.s.${s}`, a);
const LABELS: OrganizeLabel[] = ["documents", "images", "videos", "audio", "archives", "fonts", "code", "others"];
type Move = OrganizePlanResult["moves"][number];

export default function Organize({ spec }: { spec: ToolSpec }) {
  const { files } = useBench(spec.id);
  const folder = files[0];
  const [{ scheme, recursive, every, off }, set] = useToolState("files.organize", {
    scheme: "by_type",
    recursive: false,
    every: "month",
    off: [] as string[],
  });
  const [plan, setPlan] = useState<OrganizePlanResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [version, again] = useState(0);
  const args = useMemo(
    () =>
      folder && {
        folder: folder.path,
        scheme,
        recursive,
        date_folders: every,
        labels: Object.fromEntries(LABELS.map((l) => [l, t(`files.organize.label.${l}`)])),
      },
    [folder, scheme, recursive, every],
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: `version` asks for a fresh plan after moving
  useEffect(() => {
    if (!args) return;
    const abort = new AbortController();
    setPlan(null);
    call<OrganizePlanResult>("files.organize_plan", args, { signal: abort.signal })
      .then((p) => !abort.signal.aborted && setPlan(p))
      .catch((e) => !abort.signal.aborted && toastError(e));
    return () => abort.abort();
  }, [args, version]);

  const skip = useMemo(() => new Set(off), [off]);
  const rows = useMemo(() => {
    const groups = new Map<string, Move[]>();
    for (const m of plan?.moves ?? []) {
      const d = dirName(m.to);
      groups.set(d, [...(groups.get(d) ?? []), m]);
    }
    return [...groups].flatMap(([dir, moves]) => [
      { dir, moves, move: undefined },
      ...moves.map((move) => ({ dir, moves, move })),
    ]);
  }, [plan]);
  if (!folder || !args) return <EmptyMat spec={spec} />;

  const chosen = plan?.moves.filter((m) => !skip.has(m.from)) ?? [];
  const undo = async (journal_id: string) => {
    try {
      const r = await call<UndoMovesResult>("files.undo_moves", { journal_id });
      toast(t("ui.undone", { n: r.restored }));
      again((n) => n + 1);
    } catch (e) {
      toastError(e);
    }
  };
  const apply = async () => {
    setBusy(true);
    try {
      const r = await call<OrganizeApplyResult>("files.organize_apply", { ...args, only: chosen.map((m) => m.from) });
      toast(k("done", { n: r.moved }), { action: { label: t("ui.undo"), run: () => void undo(r.journal_id) } });
      set({ off: [] });
      again((n) => n + 1);
    } catch (e) {
      toastError(e);
    } finally {
      setBusy(false);
    }
  };
  const mark = (paths: string[], on: boolean) =>
    set({ off: on ? off.filter((p) => !paths.includes(p)) : [...new Set([...off, ...paths])] });
  return (
    <div className="split rev">
      <div className="split-main flush">
        {!plan || busy ? (
          <Working text={t("ui.working")} onCancel={() => patchBench(spec.id, { files: [] })} />
        ) : !rows.length ? (
          <Blank title={k("nothing")}>
            {plan.skipped.length ? k("left_alone", { n: plan.skipped.length }) : undefined}
          </Blank>
        ) : (
          <Rows
            label={k("plan")}
            items={rows}
            row={({ dir, moves, move }) =>
              move ? (
                <div className="dup-row" data-off={skip.has(move.from) || undefined}>
                  <Check
                    checked={!skip.has(move.from)}
                    label={baseName(move.from)}
                    onChange={(v) => mark([move.from], v)}
                  />
                  <span className="ellipsis grow">
                    {relative(move.from, folder.path)}
                    {move.numbered && <span className="faint"> → {baseName(move.to)}</span>}
                  </span>
                  <span className="num faint">{bytes(move.size)}</span>
                </div>
              ) : (
                <div className="group-row">
                  <Check
                    checked={moves.some((m) => !skip.has(m.from))}
                    label={relative(dir, folder.path)}
                    onChange={(v) =>
                      mark(
                        moves.map((m) => m.from),
                        v,
                      )
                    }
                  />
                  <span className="grow ellipsis">{relative(dir, folder.path)}</span>
                  <span className="num dim">{moves.length}</span>
                </div>
              )
            }
          />
        )}
        <footer className="bench-foot">
          <span className="dim grow ellipsis">
            {plan &&
              rows.length > 0 &&
              (plan.skipped.length ? k("left_alone", { n: plan.skipped.length }) : k("undo_hint"))}
          </span>
          <Button
            variant="primary"
            className="run"
            disabled={!chosen.length || busy}
            onClick={apply}
            icon={busy ? <ArrowCounterClockwise size={14} /> : undefined}
          >
            {k("move", { n: chosen.length })}
          </Button>
        </footer>
      </div>
      <div className="split-controls scroll">
        <PathField
          folder
          label={t("ui.folder")}
          value={folder.path}
          onChange={(path) => patchBench(spec.id, { files: [entryOf(path, "folder")] })}
        />
        <Field label={k("by")}>
          {({ id }) => (
            <Select
              id={id}
              value={scheme}
              options={["by_type", "by_date", "by_extension"].map((v) => ({ value: v, label: k(v) }))}
              onChange={(v) => set({ scheme: v, off: [] })}
            />
          )}
        </Field>
        {scheme === "by_date" && (
          <Segmented
            label={k("every")}
            value={every}
            options={["month", "year"].map((v) => ({ value: v, label: k(v) }))}
            onChange={(v) => set({ every: v })}
          />
        )}
        <Field label={k("recursive")} hint={k("recursive_hint")} inline>
          {({ id }) => <Switch checked={recursive} labelledBy={`${id}-l`} onChange={(v) => set({ recursive: v })} />}
        </Field>
      </div>
    </div>
  );
}
