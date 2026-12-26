import {
  ArrowCounterClockwise,
  CaretLeft,
  CaretRight,
  Copy,
  DotsThree,
  Eye,
  EyeSlash,
  Folder,
  FolderOpen,
  FolderPlus,
  MagnifyingGlass,
  Plus,
  Stop,
  Trash,
  UploadSimple,
  WarningCircle,
} from "@phosphor-icons/react";
import { useEffect, useMemo, useRef, useState } from "react";
import { bytes, percent } from "@/lib/format";
import { errorText, t, tAny, toolDesc, toolName } from "@/lib/i18n";
import { ipc, toError } from "@/lib/ipc";
import { fold } from "@/lib/search";
import type { AppError, FileKind, ToolSpec, Workflow } from "@/lib/types";
import { Button, Dialog, IconButton, Menu, type MenuItem } from "@/ui";
import { Outcome } from "@/workbench/FileBench";
import { FileTable, reveal } from "@/workbench/FileTable";
import { FfmpegPrompt, useRequirements } from "@/workbench/ffmpeg";
import { OutputPicker } from "@/workbench/OutputBar";
import { ParamFields, PresetMenu } from "@/workbench/ParamPanel";
import { keyOf } from "./commands";
import { blankFlow, fits, flowName, kindsAlong, summary } from "./flow";
import { iconOf } from "./icons";
import { jobProgress, runWorkflow, undoJob, useJob } from "./jobs";
import { addWorkflowFiles, defaults, EMPTY_FLOW, go, toast, toastError, useApp, useToolState } from "./store";

function StepPicker({
  kinds,
  onPick,
  onClose,
}: {
  kinds: FileKind[] | null;
  onPick: (spec: ToolSpec) => void;
  onClose: () => void;
}) {
  const tools = useApp((s) => s.tools);
  const [q, setQ] = useState("");
  const list = useMemo(() => {
    const words = fold(q).split(/\s+/).filter(Boolean);
    return [...tools.values()]
      .filter((x) => x.chainable && fits(x, kinds))
      .filter((x) =>
        words.every((w) => fold(`${toolName(x.id)} ${toolDesc(x.id)} ${tAny([`${x.id}.keywords`], "")}`).includes(w)),
      );
  }, [q, tools, kinds]);
  return (
    <Dialog title={t("ui.add_step")} onClose={onClose}>
      <div className="search-field">
        <MagnifyingGlass size={14} />
        <input
          className="input"
          autoFocus
          value={q}
          onChange={(e) => setQ(e.target.value)}
          aria-label={t("ui.filter")}
          placeholder={t("ui.filter")}
          onKeyDown={(e) => {
            if (e.key === "Enter" && list[0]) onPick(list[0]);
          }}
        />
      </div>
      <ul className="picker scroll">
        {list.map((x) => {
          const Glyph = iconOf(x.id, x.category);
          return (
            <li key={x.id}>
              <button type="button" className="tool-open" onClick={() => onPick(x)}>
                <Glyph size={18} />
                <span className="tool-text">
                  <span className="tool-name">{toolName(x.id)}</span>
                  <span className="dim tool-desc">{toolDesc(x.id)}</span>
                </span>
              </button>
            </li>
          );
        })}
        {!list.length && <li className="dim">{t("ui.no_step_fits")}</li>}
      </ul>
    </Dialog>
  );
}

const findFlow = (id: string): Workflow => {
  const { workflows, boot } = useApp.getState();
  if (id.startsWith("template:")) {
    const w = boot.templates.find((x) => `template:${x.id}` === id);
    return w ? { ...w, id: "", name: flowName(w) } : blankFlow();
  }
  return workflows.find((w) => w.id === id) ?? blankFlow();
};

export default function WorkflowEditor({ id }: { id: string }) {
  const tools = useApp((s) => s.tools);
  const stored = useMemo(() => findFlow(id), [id]);
  const [flow, setFlow] = useToolState<Workflow>(`flow:${id}`, stored);
  const [{ files, selected, job: jobId }, setRun] = useToolState("workflow", EMPTY_FLOW);
  const [at, setAt] = useState(0);
  const [adding, setAdding] = useState<number | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const job = useJob(jobId);
  const running = !!job && !job.summary;
  const kinds = kindsAlong(flow.steps, tools);
  const step = flow.steps[at];
  const spec = step && tools.get(step.tool);
  const dirty = JSON.stringify(flow) !== JSON.stringify(id === "new" || id.startsWith("template:") ? null : stored);
  const broken = flow.steps.findIndex((s, i) => {
    const x = tools.get(s.tool);
    return s.enabled && (!x || !fits(x, kinds[i] ?? null));
  });
  const needsFfmpeg = flow.steps
    .map((s) => s.enabled && tools.get(s.tool))
    .find((x): x is ToolSpec => !!x && x.requires.includes("ffmpeg"));
  const ready = useRequirements(needsFfmpeg ?? ({ requires: [] } as unknown as ToolSpec));
  const active = flow.steps.some((s) => s.enabled);
  const can = files.length > 0 && active && broken < 0 && ready === true && !running;

  const setSteps = (steps: Workflow["steps"]) => {
    setFlow({ steps });
    setError(null);
  };
  const move = (from: number, to: number) => {
    const steps = [...flow.steps];
    const [s] = steps.splice(from, 1);
    if (s) steps.splice(to, 0, s);
    setSteps(steps);
    setAt(to);
  };
  const add = (x: ToolSpec) => {
    const where = adding ?? flow.steps.length;
    setSteps([
      ...flow.steps.slice(0, where),
      { tool: x.id, params: defaults(x), enabled: true },
      ...flow.steps.slice(where),
    ]);
    setAt(where);
    setAdding(null);
  };
  const save = async () => {
    try {
      const saved = await ipc.saveWorkflow({ ...flow, name: flow.name.trim() || t("ui.new_workflow") });
      useApp.setState((s) => ({
        workflows: s.workflows.some((w) => w.id === saved.id)
          ? s.workflows.map((w) => (w.id === saved.id ? saved : w))
          : [...s.workflows, saved],
        tool: { ...s.tool, [`flow:${id}`]: undefined, [`flow:${saved.id}`]: undefined },
        // The draft's address no longer means anything once it has an id.
        route: { view: "workflow", id: saved.id },
      }));
      toast(t("ui.saved"));
    } catch (e) {
      toastError(e);
    }
  };
  const run = async () => {
    if (!can) return;
    try {
      setRun({ job: await runWorkflow({ ...flow, name: flowName(flow) }, files) });
      setError(null);
    } catch (e) {
      const err = toError(e);
      setError(err);
      toast(errorText(err), { tone: "err", detail: err.detail });
    }
  };
  const latest = useRef(run);
  latest.current = run;
  useEffect(() => {
    const go = () => void latest.current();
    addEventListener("xnz:run", go);
    return () => removeEventListener("xnz:run", go);
  }, []);

  const more: MenuItem[] = [
    {
      label: t("ui.export"),
      icon: <UploadSimple size={15} />,
      disabled: !flow.steps.length,
      onClick: async () => {
        const path = await ipc.pickSave(`${flowName(flow)}.xnzflow.json`);
        if (path)
          await ipc
            .exportWorkflow({ ...flow, name: flowName(flow) }, path)
            .then(() => toast(t("ui.saved")), toastError);
      },
    },
  ];
  if (flow.id)
    more.push(
      {
        label: t("ui.duplicate"),
        icon: <Copy size={15} />,
        onClick: () => {
          useApp.setState((s) => ({
            tool: { ...s.tool, "flow:new": { ...flow, id: "", name: t("ui.copy_of", { name: flow.name }) } },
          }));
          go({ view: "workflow", id: "new" });
        },
      },
      {
        label: t("ui.delete"),
        icon: <Trash size={15} />,
        danger: true,
        separator: true,
        onClick: async () => {
          try {
            await ipc.deleteWorkflow(flow.id);
            useApp.setState((s) => ({ workflows: s.workflows.filter((w) => w.id !== flow.id) }));
            go({ view: "workflows" });
            toast(t("ui.workflow_deleted", { name: flow.name }), {
              action: {
                label: t("ui.undo"),
                run: () =>
                  void ipc
                    .saveWorkflow(flow)
                    .then((w) => useApp.setState((s) => ({ workflows: [...s.workflows, w] })))
                    .catch(toastError),
              },
            });
          } catch (e) {
            toastError(e);
          }
        },
      },
    );

  const total = files.reduce((n, f) => n + f.size, 0);
  const sum = job?.summary;
  return (
    <div className="view tool-view">
      <header className="view-head">
        <input
          className="title-input"
          value={flow.name}
          placeholder={t("ui.new_workflow")}
          aria-label={t("ui.name")}
          maxLength={80}
          onChange={(e) => setFlow({ name: e.target.value })}
        />
        <span className="grow" />
        <Menu label={t("ui.more")} icon={<DotsThree size={18} weight="bold" />} items={more} />
        <Button disabled={!dirty || !flow.steps.length} onClick={save}>
          {t("ui.save")}
        </Button>
      </header>
      <div className="view-body">
        <div className={`bench flow ${spec ? "" : "no-panel"}`}>
          <div className="bench-main">
            <div className="mat bench-stage flow-stage scroll">
              {ready === false && (
                <div className="flow-gate">
                  <FfmpegPrompt />
                </div>
              )}
              <ol className="flow-steps">
                {flow.steps.map((s, i) => {
                  const x = tools.get(s.tool);
                  const Glyph = iconOf(s.tool, x?.category ?? "general");
                  const bad = i === broken;
                  return (
                    <li key={i} className="flow-cell">
                      <button
                        type="button"
                        className="flow-step"
                        aria-current={i === at}
                        data-off={!s.enabled || undefined}
                        data-bad={bad || undefined}
                        onClick={() => setAt(i)}
                        onKeyDown={(e) => {
                          if (e.key === "Delete") setSteps(flow.steps.filter((_, k) => k !== i));
                          if (e.altKey && e.key === "ArrowLeft" && i > 0) {
                            e.preventDefault();
                            e.stopPropagation();
                            move(i, i - 1);
                          }
                          if (e.altKey && e.key === "ArrowRight" && i < flow.steps.length - 1) {
                            e.preventDefault();
                            e.stopPropagation();
                            move(i, i + 1);
                          }
                        }}
                      >
                        <span className="row" style={{ gap: 7 }}>
                          <Glyph size={17} />
                          <span className="tool-name">{x ? toolName(s.tool) : s.tool}</span>
                        </span>
                        <span className={`flow-sum ${bad ? "err-text" : "dim"}`}>
                          {bad ? (
                            <>
                              <WarningCircle size={13} /> {t(x ? "ui.step_mismatch" : "ui.step_unknown")}
                            </>
                          ) : (
                            x && summary(x, s.params)
                          )}
                        </span>
                      </button>
                      <button
                        type="button"
                        className="flow-join"
                        aria-label={t("ui.add_step_here")}
                        data-tip={t("ui.add_step_here")}
                        onClick={() => setAdding(i + 1)}
                      >
                        <CaretRight size={14} className="join-line" />
                        <Plus size={13} className="join-plus" />
                      </button>
                    </li>
                  );
                })}
                <li className="flow-cell">
                  <button type="button" className="flow-step add" onClick={() => setAdding(flow.steps.length)}>
                    <Plus size={16} />
                    {t(flow.steps.length ? "ui.add_step" : "ui.add_first_step")}
                  </button>
                </li>
              </ol>
            </div>
            <div className="bench-list">
              <div className="list-head">
                <span className="dim">
                  {files.length ? (
                    <>
                      {t("ui.n_files", { n: files.length })} <span className="faint num">{bytes(total)}</span>
                    </>
                  ) : (
                    t("ui.flow_files")
                  )}
                </span>
                <span className="grow" />
                <Button
                  small
                  icon={<Plus size={14} />}
                  onClick={async () => addWorkflowFiles(await ipc.listFiles(await ipc.pickFiles([]), ["any"]))}
                >
                  {t("ui.choose_files")}
                </Button>
                <IconButton
                  small
                  label={t("ui.choose_folder")}
                  icon={<FolderPlus size={15} />}
                  onClick={async () => {
                    const dir = await ipc.pickFolder();
                    if (dir) addWorkflowFiles(await ipc.listFiles([dir], ["any"]));
                  }}
                />
                <IconButton
                  small
                  label={t("ui.clear_list")}
                  icon={<Trash size={15} />}
                  disabled={!files.length || running}
                  onClick={() => setRun({ ...EMPTY_FLOW })}
                />
              </div>
              {files.length > 0 ? (
                <FileTable
                  files={files}
                  selected={Math.min(selected, files.length - 1)}
                  onSelect={(i) => setRun({ selected: i })}
                  onRemove={(i) => setRun((s) => ({ files: s.files.filter((_, k) => k !== i), selected: 0 }))}
                  job={job}
                />
              ) : (
                <p className="list-empty faint">
                  <Folder size={18} />
                  {t("ui.drop_anywhere")}
                </p>
              )}
            </div>
          </div>
          {step && spec && (
            <aside className="bench-panel" aria-label={t("ui.options")}>
              <div className="panel-head">
                <h3 className="ellipsis">{toolName(spec.id)}</h3>
                <span className="row" style={{ gap: 0 }}>
                  <IconButton
                    small
                    label={t("ui.move_left")}
                    icon={<CaretLeft size={14} />}
                    disabled={at === 0}
                    onClick={() => move(at, at - 1)}
                  />
                  <IconButton
                    small
                    label={t("ui.move_right")}
                    icon={<CaretRight size={14} />}
                    disabled={at === flow.steps.length - 1}
                    onClick={() => move(at, at + 1)}
                  />
                  <IconButton
                    small
                    label={t(step.enabled ? "ui.disable_step" : "ui.enable_step")}
                    icon={step.enabled ? <Eye size={15} /> : <EyeSlash size={15} />}
                    onClick={() => setSteps(flow.steps.map((s, i) => (i === at ? { ...s, enabled: !s.enabled } : s)))}
                  />
                  <IconButton
                    small
                    label={t("ui.remove_step")}
                    icon={<Trash size={14} />}
                    onClick={() => {
                      setSteps(flow.steps.filter((_, i) => i !== at));
                      setAt(Math.max(0, at - 1));
                    }}
                  />
                </span>
              </div>
              <div className="panel-body scroll" key={at}>
                <ParamFields
                  spec={spec}
                  values={{ ...defaults(spec), ...step.params }}
                  onChange={(p) =>
                    setSteps(flow.steps.map((s, i) => (i === at ? { ...s, params: { ...s.params, ...p } } : s)))
                  }
                  error={error}
                />
                <PresetMenu
                  spec={spec}
                  params={step.params}
                  onApply={(params) => setSteps(flow.steps.map((s, i) => (i === at ? { ...s, params } : s)))}
                />
              </div>
            </aside>
          )}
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
              <OutputPicker value={flow.output} onChange={(output) => setFlow({ output })} />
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
              <Button variant="primary" className="run" disabled={!can} onClick={run} data-tip={keyOf("run")}>
                {files.length ? t("ui.run_on", { n: files.length }) : t("ui.run")}
              </Button>
            )}
          </footer>
        </div>
      </div>
      {adding !== null && (
        <StepPicker
          kinds={flow.steps.length ? (kinds[adding] ?? null) : ["any"]}
          onPick={add}
          onClose={() => setAdding(null)}
        />
      )}
    </div>
  );
}
