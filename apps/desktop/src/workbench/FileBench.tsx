import { ArrowCounterClockwise, FolderOpen, FolderPlus, Plus, SortAscending, Stop, Trash } from "@phosphor-icons/react";
import { type CSSProperties, type ReactNode, useEffect, useMemo, useRef, useState } from "react";
import { keyOf } from "@/app/commands";
import { jobProgress, runJob, undoJob, useJob } from "@/app/jobs";
import { addFiles, patchBench, toast, toastError, useBench } from "@/app/store";
import { bytes, duration, percent } from "@/lib/format";
import { errorText, t, toolName } from "@/lib/i18n";
import { fileUrl, ipc, thumbUrl, toError } from "@/lib/ipc";
import type { AppError, FileEntry, ParamValues, Preview, Probe, ToolSpec } from "@/lib/types";
import { Button, Callout, IconButton, Menu } from "@/ui";
import { FileTable, reveal } from "./FileTable";
import { FfmpegPrompt, useFfmpegMissing, useRequirements } from "./ffmpeg";
import { MatPreview, sideOf } from "./Mat";
import { OutputPicker } from "./OutputBar";
import { ParamFields, PresetMenu } from "./ParamPanel";
import { Report, type ReportData } from "./Report";

const BROWSER_IMAGES = new Set(["png", "jpg", "jpeg", "webp", "gif", "bmp", "avif", "svg", "ico"]);

/** Imperative verb for the run button, taken from the tool's own name when it starts with one. */
export function verb(spec: ToolSpec): string {
  const first = toolName(spec.id).split(" ")[0] ?? "";
  const pt = t(`${spec.id}.name`, undefined, "pt-BR").split(" ")[0] ?? "";
  return /(ar|er|ir|or)$/i.test(pt) ? first : t("ui.run");
}

export function useProbe(file?: FileEntry): Probe | undefined {
  const [probe, setProbe] = useState<{ path: string; data?: Probe }>();
  const missing = useFfmpegMissing();
  // biome-ignore lint/correctness/useExhaustiveDependencies: once FFmpeg is installed, videos have a size to show
  useEffect(() => {
    if (!file) return;
    let live = true;
    void ipc
      .probe([file.path])
      .then(([data]) => live && setProbe({ path: file.path, data }))
      .catch(() => {});
    return () => {
      live = false;
    };
  }, [file, missing]);
  return probe && probe.path === file?.path ? probe.data : undefined;
}

export interface StageProps {
  spec: ToolSpec;
  file: FileEntry;
  probe?: Probe;
  params: ParamValues;
  onParams: (patch: ParamValues) => void;
}

function DefaultStage({ spec, file, probe, params }: StageProps) {
  const [after, setAfter] = useState<{ path: string; preview: Preview } | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<AppError | null>(null);
  const live = spec.live_preview && spec.arity === "each";
  const key = JSON.stringify(params);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` stands for the values in `params`
  useEffect(() => {
    if (!live) return;
    let current = true;
    setBusy(true);
    const timer = setTimeout(async () => {
      try {
        const preview = await ipc.preview(spec.id, spec.id, file.path, params);
        if (!current) return;
        setAfter({ path: file.path, preview });
        setError(null);
      } catch (e) {
        const err = toError(e);
        if (current && err.code !== "cancelled") {
          setError(err);
          setAfter(null);
        }
      }
      if (current) setBusy(false);
    }, 140);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [live, spec.id, file.path, key]);

  // Formats the webview can't show (HEIC, TIFF, video, PDF) are drawn by the backend.
  const url = BROWSER_IMAGES.has(file.ext) ? fileUrl(file.path) : thumbUrl(file.path, 1600);
  const before = sideOf(url, file.size, probe);
  return (
    <>
      <MatPreview before={before} after={after?.path === file.path ? after.preview : null} busy={busy} />
      {error && error.code !== "invalid_param" && (
        <div className="stage-error">
          <Callout tone="err" title={errorText(error)}>
            <span className="selectable">{error.detail}</span>
          </Callout>
        </div>
      )}
    </>
  );
}

export function EmptyMat({ spec, extra }: { spec: ToolSpec; extra?: ReactNode }) {
  const folders = spec.accepts.includes("folder");
  const only = folders && spec.accepts.length === 1;
  const kinds = spec.accepts.filter((k) => k !== "any" && k !== "folder");
  const pick = async () => addFiles(spec.id, await ipc.pickFiles(kinds));
  const pickFolder = async () => {
    const dir = await ipc.pickFolder();
    if (dir) await addFiles(spec.id, [dir]);
  };
  return (
    <div className="mat empty-mat">
      <div className="empty-body">
        <h2>{t(only ? "ui.drop_folder" : "ui.drop_here")}</h2>
        <p className="dim">
          {kinds.length ? kinds.map((k) => t(`kind.${k}`)).join(", ") : t(only ? "kind.folder" : "kind.any")}
        </p>
        <div className="row" style={{ justifyContent: "center", marginTop: 14 }}>
          {!only && (
            <Button variant="primary" icon={<Plus size={15} />} onClick={pick} autoFocus>
              {t("ui.choose_files")}
            </Button>
          )}
          <Button variant={only ? "primary" : "default"} icon={<FolderPlus size={15} />} onClick={pickFolder}>
            {t("ui.choose_folder")}
          </Button>
        </div>
        {extra}
      </div>
    </div>
  );
}

/** The screen of every file tool that doesn't bring its own. `Stage` replaces the preview area. */
export function FileBench({
  spec,
  Stage = DefaultStage,
  wide,
}: {
  spec: ToolSpec;
  Stage?: (p: StageProps) => ReactNode;
  wide?: boolean;
}) {
  const { files, selected, params, output, job: jobId, error } = useBench(spec.id);
  const job = useJob(jobId);
  const ready = useRequirements(spec);
  const file = files[Math.min(selected, files.length - 1)];
  const probe = useProbe(file);
  const report = spec.produces === "report";
  const collect = spec.arity === "collect";
  const running = !!job && !job.summary;
  const patch = (p: Parameters<typeof patchBench>[1]) => patchBench(spec.id, p);
  const setParams = (p: ParamValues) => patch({ params: { ...params, ...p }, error: null });
  const enough = files.length >= Math.max(1, spec.min_inputs);

  const run = async () => {
    if (!enough || running || ready !== true) return;
    try {
      patch({ job: await runJob(spec.id, files, params, output), error: null });
    } catch (e) {
      const err = toError(e);
      patch({ error: err });
      if (!err.param) toastError(err);
    }
  };
  const latest = useRef(run);
  latest.current = run;

  // Inspecting is the whole point of a report tool: do it as soon as there is something to inspect.
  useEffect(() => {
    if (report && files.length && !jobId && ready) void latest.current();
  }, [report, files, jobId, ready]);

  useEffect(() => {
    const go = () => void latest.current();
    addEventListener("xnz:run", go);
    return () => removeEventListener("xnz:run", go);
  }, []);

  const move = (from: number, to: number) => {
    const next = [...files];
    const [f] = next.splice(from, 1);
    if (f) next.splice(to, 0, f);
    patch({ files: next, job: null });
  };
  const remove = (i: number) =>
    patch({
      files: files.filter((_, k) => k !== i),
      selected: Math.max(0, Math.min(selected, files.length - 2)),
      job: files.length === 1 ? null : jobId,
    });
  const total = useMemo(() => files.reduce((n, f) => n + f.size, 0), [files]);

  if (ready === false)
    return (
      <div className="bench-gate">
        <FfmpegPrompt />
      </div>
    );
  if (!file) return <EmptyMat spec={spec} />;

  const at = job?.index.get(file.path);
  const item = at === undefined ? undefined : job?.items[at];
  const sum = job?.summary;
  const label = collect || files.length === 1 ? verb(spec) : `${verb(spec)} ${t("ui.n_files", { n: files.length })}`;
  return (
    <div className={`bench ${report ? "no-panel" : ""} ${wide ? "wide" : ""}`}>
      <div className="bench-main">
        <div className="bench-stage">
          {report ? (
            item?.report ? (
              <Report tool={spec.id} data={item.report as ReportData} />
            ) : (
              item?.error && (
                <Callout tone="err" title={errorText(item.error)}>
                  {item.error.detail}
                </Callout>
              )
            )
          ) : (
            <Stage key={spec.id} spec={spec} file={file} probe={probe} params={params} onParams={setParams} />
          )}
        </div>
        <div className="bench-list" style={{ "--rows": files.length } as CSSProperties}>
          <div className="list-head">
            <span className="dim">
              {t("ui.n_files", { n: files.length })} <span className="faint num">{bytes(total)}</span>
            </span>
            <span className="grow" />
            {collect && files.length > 1 && (
              <Button
                small
                variant="ghost"
                icon={<SortAscending size={14} />}
                onClick={() =>
                  patch({
                    files: [...files].sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true })),
                    job: null,
                  })
                }
              >
                {t("ui.sort_name")}
              </Button>
            )}
            <Menu
              label={t("ui.add")}
              icon={<Plus size={15} />}
              items={[
                {
                  label: t("ui.choose_files"),
                  icon: <Plus size={15} />,
                  onClick: async () =>
                    addFiles(spec.id, await ipc.pickFiles(spec.accepts.filter((k) => k !== "any" && k !== "folder"))),
                },
                {
                  label: t("ui.choose_folder"),
                  icon: <FolderPlus size={15} />,
                  onClick: async () => {
                    const dir = await ipc.pickFolder();
                    if (dir) await addFiles(spec.id, [dir]);
                  },
                },
              ]}
            />
            <IconButton
              label={t("ui.clear_list")}
              icon={<Trash size={15} />}
              disabled={running}
              onClick={() => patch({ files: [], selected: 0, job: null, error: null })}
            />
          </div>
          <FileTable
            files={files}
            selected={Math.min(selected, files.length - 1)}
            onSelect={(i) => patch({ selected: i })}
            onRemove={remove}
            onMove={collect ? move : undefined}
            job={job}
          />
        </div>
      </div>
      {!report && (
        <aside className="bench-panel" aria-label={t("ui.options")}>
          <div className="panel-head">
            <h3>{t("ui.options")}</h3>
            <PresetMenu spec={spec} params={params} onApply={(p) => patch({ params: p, error: null })} />
          </div>
          <div className="panel-body scroll">
            <ParamFields spec={spec} values={params} onChange={setParams} error={error} />
          </div>
        </aside>
      )}
      {!report && (
        <footer className="bench-foot">
          {running && <div className="foot-progress" style={{ scale: `${jobProgress(job)} 1` }} />}
          {sum && !job?.undone ? (
            <div className="row grow" role="status">
              <span className="ellipsis">
                <Outcome sum={sum} />
              </span>
              {sum.outputs[0] && (
                <Button small icon={<FolderOpen size={14} />} onClick={() => reveal(sum.outputs[0]!.path)}>
                  {t("ui.show_in_folder")}
                </Button>
              )}
              {sum.can_undo && (
                <Button
                  small
                  variant="ghost"
                  icon={<ArrowCounterClockwise size={14} />}
                  onClick={() =>
                    jobId &&
                    undoJob(jobId)
                      .then((n) => toast(t("ui.undone", { n })))
                      .catch(toastError)
                  }
                >
                  {t("ui.undo")}
                </Button>
              )}
            </div>
          ) : (
            <OutputPicker value={output} onChange={(o) => patch({ output: o })} single={collect} />
          )}
          {(!sum || job?.undone) && <span className="grow" />}
          {running ? (
            <>
              <span className="num dim" aria-live="polite">
                {job.total > 1 ? `${job.settled}/${job.total}` : percent(jobProgress(job))}
              </span>
              <Button icon={<Stop size={14} weight="fill" />} onClick={() => ipc.cancelJob(job.id)}>
                {t("ui.cancel")}
              </Button>
            </>
          ) : (
            <Button
              variant="primary"
              className="run"
              disabled={!enough || ready !== true}
              onClick={run}
              data-tip={keyOf("run")}
            >
              {enough ? label : t("ui.needs_n", { n: spec.min_inputs })}
            </Button>
          )}
        </footer>
      )}
    </div>
  );
}

export function Outcome({ sum }: { sum: NonNullable<ReturnType<typeof useJob>>["summary"] & object }) {
  const parts = [t("ui.n_done", { n: sum.done })];
  if (sum.failed) parts.push(t("ui.n_failed", { n: sum.failed }));
  if (sum.skipped) parts.push(t("ui.n_skipped", { n: sum.skipped }));
  if (sum.cancelled) parts.push(t("ui.cancelled"));
  const saved = sum.bytes_in ? 1 - sum.bytes_out / sum.bytes_in : 0;
  return (
    <>
      <strong>{parts.join(", ")}</strong>{" "}
      <span className="num dim">
        {sum.bytes_out > 0 && `${bytes(sum.bytes_in)} → ${bytes(sum.bytes_out)}`}
        {saved > 0.005 && ` (${percent(-saved)})`} {duration(sum.ms)}
      </span>
    </>
  );
}
