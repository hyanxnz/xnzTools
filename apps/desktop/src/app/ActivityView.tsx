import { ArrowCounterClockwise, FolderOpen, Repeat, Stop, Trash } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { bytes, percent, relTime } from "@/lib/format";
import { t, toolName } from "@/lib/i18n";
import { ipc } from "@/lib/ipc";
import type { HistoryEntry } from "@/lib/types";
import { Button, IconButton, Progress } from "@/ui";
import { openPath } from "@/workbench/FileTable";
import { FlowArrow, iconOf } from "./icons";
import { type Job, jobProgress, undoJob, useJobs } from "./jobs";
import { addWorkflowFiles, EMPTY_FLOW, go, openTool, toast, toastError, useApp } from "./store";

async function openFlow(id: string, paths: string[]) {
  try {
    const files = await ipc.listFiles(paths, ["any"]);
    useApp.setState((s) => ({ tool: { ...s.tool, workflow: EMPTY_FLOW } }));
    addWorkflowFiles(files);
    go({ view: "workflow", id });
  } catch (e) {
    toastError(e);
  }
}

const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;
const jobName = (tool: string, title?: string) =>
  title ??
  (useApp.getState().tools.has(tool)
    ? toolName(tool)
    : (useApp.getState().workflows.find((w) => w.id === tool)?.name ?? t("ui.workflow")));

function Running({ job }: { job: Job }) {
  const spec = useApp.getState().tools.get(job.tool);
  const Glyph = spec ? iconOf(job.tool, spec.category) : FlowArrow;
  const p = jobProgress(job);
  return (
    <li className="log-row running">
      <Glyph size={18} />
      <button
        type="button"
        className="log-main link"
        onClick={() => (spec ? go({ view: "tool", id: job.tool }) : go({ view: "workflows" }))}
      >
        <span className="tool-name">{jobName(job.tool, job.title)}</span>
        <Progress value={p} label={jobName(job.tool, job.title)} />
      </button>
      <span className="num dim">{job.total > 1 ? `${job.settled}/${job.total}` : percent(p)}</span>
      <Button small icon={<Stop size={13} weight="fill" />} onClick={() => ipc.cancelJob(job.id)}>
        {t("ui.cancel")}
      </Button>
    </li>
  );
}

function Past({ e, undo }: { e: HistoryEntry; undo?: () => void }) {
  const spec = useApp.getState().tools.get(e.tool);
  const Glyph = spec ? iconOf(e.tool, spec.category) : FlowArrow;
  const flow = useApp((s) => s.workflows.some((w) => w.id === e.tool));
  const saved = e.bytes_in && e.bytes_out ? e.bytes_out / e.bytes_in - 1 : 0;
  return (
    <li className="log-row">
      <Glyph size={18} />
      <span className="log-main">
        <span className="tool-name">{jobName(e.tool, e.name)}</span>
        <span className="dim ellipsis">
          {e.files[0] ? fileName(e.files[0]) : ""}
          {e.count > 1 && ` ${t("ui.and_more", { n: e.count - 1 })}`}
          {e.failed > 0 && <span className="err-text">, {t("ui.n_failed", { n: e.failed })}</span>}
        </span>
      </span>
      {Math.abs(saved) > 0.005 && (
        <span className="num dim">
          {bytes(e.bytes_out)}{" "}
          <span className={saved < 0 ? "saved" : ""}>{percent(saved).replace(/^(?=\d)/, "+")}</span>
        </span>
      )}
      <time
        className="faint log-time"
        dateTime={new Date(e.at).toISOString()}
        data-tip={new Date(e.at).toLocaleString()}
      >
        {relTime(e.at)}
      </time>
      <span className="row" style={{ gap: 2 }}>
        {undo && <IconButton small label={t("ui.undo")} icon={<ArrowCounterClockwise size={14} />} onClick={undo} />}
        {(spec || flow) && (
          <IconButton
            small
            label={t("ui.do_again")}
            icon={<Repeat size={14} />}
            onClick={() => (spec ? openTool(e.tool, { params: e.params, paths: e.files }) : openFlow(e.tool, e.files))}
          />
        )}
        <IconButton
          small
          label={t("ui.open_result_folder")}
          icon={<FolderOpen size={14} />}
          disabled={!e.output_dir}
          onClick={() => e.output_dir && openPath(e.output_dir)}
        />
      </span>
    </li>
  );
}

export function ActivityView() {
  const jobs = [...useJobs().values()];
  const running = jobs.filter((j) => !j.summary);
  const settled = jobs.length - running.length;
  const keeps = useApp((s) => s.settings.history);
  const [past, setPast] = useState<HistoryEntry[] | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a finished job adds an entry
  useEffect(() => {
    void ipc.history().then(setPast).catch(toastError);
  }, [settled]);
  const undoable = jobs.filter((j) => j.summary?.can_undo && !j.undone);
  /** Entries on disk don't know job ids; the start time ties this session's jobs to them. */
  const undoFor = (e: HistoryEntry) => {
    const j = undoable.find(
      (x) =>
        x.tool === e.tool && x.paths[0] === e.files[0] && Math.abs((x.summary?.ms ?? 0) + x.startedAt - e.at) < 2500,
    );
    return (
      j &&
      (() =>
        void undoJob(j.id)
          .then((n) => toast(t("ui.undone", { n })))
          .catch(toastError))
    );
  };
  return (
    <div className="view">
      <header className="view-head">
        <h1>{t("ui.activity")}</h1>
        <span className="grow" />
        {!!past?.length && (
          <Button
            small
            variant="ghost"
            icon={<Trash size={14} />}
            onClick={() =>
              ipc
                .clearHistory()
                .then(() => setPast([]))
                .catch(toastError)
            }
          >
            {t("ui.clear_history")}
          </Button>
        )}
      </header>
      <div className="view-body scroll log">
        {running.length > 0 && (
          <ul aria-label={t("ui.running")}>
            {running.map((j) => (
              <Running key={j.id} job={j} />
            ))}
          </ul>
        )}
        {past && past.length > 0 && (
          <ul aria-label={t("ui.history")}>
            {past.map((e, i) => (
              <Past key={`${e.at}${i}`} e={e} undo={undoFor(e)} />
            ))}
          </ul>
        )}
        {past?.length === 0 && !running.length && (
          <div className="blank">
            <h2>{t("ui.nothing_yet")}</h2>
            <p className="dim">{t(keeps ? "ui.history_empty" : "ui.history_off")}</p>
          </div>
        )}
      </div>
    </div>
  );
}
