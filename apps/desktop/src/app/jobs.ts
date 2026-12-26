import { useSyncExternalStore } from "react";
import { ipc, onJobEvents } from "@/lib/ipc";
import type {
  AppError,
  InputItem,
  JobEvent,
  JobSummary,
  Note,
  OutFile,
  OutputOptions,
  ParamValues,
  Workflow,
} from "@/lib/types";

export interface ItemState {
  status: "waiting" | "running" | "done" | "skipped" | "failed";
  progress: number;
  outputs: OutFile[];
  bytesIn: number;
  ms: number;
  report?: unknown;
  note?: Note | null;
  error?: AppError;
}

/** Mutated in place: a batch of ten thousand files must not copy arrays on every event. */
export interface Job {
  id: number;
  tool: string;
  title?: string;
  paths: string[];
  index: Map<string, number>;
  items: ItemState[];
  total: number;
  settled: number;
  startedAt: number;
  summary?: JobSummary;
  undone?: boolean;
}

const jobs = new Map<number, Job>();
let version = 0;
const listeners = new Set<() => void>();
const waiting = (): ItemState => ({ status: "waiting", progress: 0, outputs: [], bytesIn: 0, ms: 0 });

function bump() {
  version++;
  for (const f of listeners) f();
}
/** Re-renders at most once per animation frame, however many events arrive. */
export const useJobs = () => {
  useSyncExternalStore(
    (f) => {
      listeners.add(f);
      return () => listeners.delete(f);
    },
    () => version,
  );
  return jobs;
};
export const useJob = (id: number | null) => {
  useJobs();
  return id === null ? undefined : jobs.get(id);
};

const ensure = (id: number): Job => {
  let j = jobs.get(id);
  if (!j) {
    j = { id, tool: "", paths: [], index: new Map(), items: [], total: 0, settled: 0, startedAt: Date.now() };
    jobs.set(id, j);
  }
  return j;
};

function apply(e: JobEvent) {
  const j = ensure(e.job);
  if (e.type === "queued") {
    j.tool = e.tool;
    j.total = e.total;
    while (j.items.length < e.total) j.items.push(waiting());
    return;
  }
  if (e.type === "finished") {
    j.summary = e.summary;
    return;
  }
  j.items[e.index] ??= waiting();
  const it = j.items[e.index]!;
  switch (e.type) {
    case "item_started":
      // The collecting half of a workflow reports on item 0 again.
      if (it.status !== "waiting") j.settled--;
      it.status = "running";
      it.progress = 0;
      return;
    case "item_progress":
      it.progress = e.value;
      return;
    case "item_done":
      Object.assign(it, {
        status: "done",
        progress: 1,
        outputs: e.outputs,
        bytesIn: e.bytes_in,
        ms: e.ms,
        report: e.report,
        note: e.note,
      });
      break;
    case "item_skipped":
      it.status = "skipped";
      break;
    case "item_failed":
      it.status = "failed";
      it.error = e.error;
  }
  j.settled++;
}

let queue: JobEvent[] = [];
let scheduled = false;
export const startJobs = () =>
  onJobEvents((events) => {
    queue.push(...events);
    if (scheduled) return;
    scheduled = true;
    // rAF stops in a hidden window, but finished jobs must still register there.
    const flush = () => {
      if (!scheduled) return;
      scheduled = false;
      const q = queue;
      queue = [];
      for (const e of q) apply(e);
      bump();
    };
    requestAnimationFrame(flush);
    setTimeout(flush, 120);
  });

function attach(id: number, paths: string[], title?: string): number {
  const j = ensure(id);
  j.paths = paths;
  j.index = new Map(paths.map((p, i) => [p, i]));
  j.title = title;
  bump();
  return id;
}

const inputs = (items: InputItem[]) => items.map(({ path, base }) => (base ? { path, base } : { path }));

export async function runJob(
  tool: string,
  items: InputItem[],
  params: ParamValues,
  output: OutputOptions,
): Promise<number> {
  return attach(
    await ipc.submit(tool, inputs(items), params, output),
    items.map((i) => i.path),
  );
}
export async function runWorkflow(wf: Workflow, items: InputItem[]): Promise<number> {
  return attach(
    await ipc.submitWorkflow(wf, inputs(items)),
    items.map((i) => i.path),
    wf.name,
  );
}
export async function undoJob(id: number): Promise<number> {
  const n = await ipc.undoJob(id);
  const j = jobs.get(id);
  if (j) j.undone = true;
  bump();
  return n;
}

/** 0..1 over the whole job, counting partial progress of running items. */
export function jobProgress(j: Job): number {
  if (j.summary) return 1;
  let partial = 0;
  for (const i of j.items) if (i.status === "running") partial += i.progress;
  return (j.settled + partial) / Math.max(1, j.total);
}

/** Resolves when the job ends. */
export function whenDone(id: number): Promise<JobSummary> {
  return new Promise((resolve) => {
    const look = () => {
      const s = jobs.get(id)?.summary;
      if (!s) return;
      listeners.delete(look);
      resolve(s);
    };
    listeners.add(look);
    look();
  });
}
