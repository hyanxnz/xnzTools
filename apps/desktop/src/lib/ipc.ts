import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AppError,
  Bootstrap,
  FileEntry,
  FileKind,
  HistoryEntry,
  InputItem,
  JobEvent,
  OutputOptions,
  ParamValues,
  Preset,
  Preview,
  Probe,
  Settings,
  Suggestion,
  TextOut,
  Workflow,
} from "./types";

/** Every rejection from the backend is an `AppError`; this normalizes the rest. */
export function toError(e: unknown): AppError {
  if (e && typeof e === "object" && "code" in e && "detail" in e) return e as AppError;
  return { code: "internal", detail: e instanceof Error ? e.message : String(e) };
}

let callSeq = 0;
const callProgress = new Map<number, (v: unknown) => void>();
void listen<{ id: number; value: unknown }>("call-progress", (e) => callProgress.get(e.payload.id)?.(e.payload.value));

export interface CallOptions<P> {
  signal?: AbortSignal;
  onProgress?: (value: P) => void;
}

/** Runs a backend function registered with `Registry::call`. Aborting the signal cancels it there too. */
export async function call<R, P = unknown>(name: string, args: unknown, opts: CallOptions<P> = {}): Promise<R> {
  const id = ++callSeq;
  if (opts.onProgress) callProgress.set(id, opts.onProgress as (v: unknown) => void);
  const cancel = () => void invoke("cancel_call", { id });
  opts.signal?.addEventListener("abort", cancel, { once: true });
  try {
    return await invoke<R>("call", { id, name, args });
  } finally {
    callProgress.delete(id);
    opts.signal?.removeEventListener("abort", cancel);
  }
}

export const ipc = {
  bootstrap: () => invoke<Bootstrap>("bootstrap"),
  ready: () => invoke<void>("ready"),
  runText: (tool: string, input: string, params: ParamValues) => invoke<TextOut>("run_text", { tool, input, params }),
  submit: (tool: string, inputs: InputItem[], params: ParamValues, output: OutputOptions) =>
    invoke<number>("submit", { request: { tool, inputs, params, output } }),
  submitWorkflow: (workflow: Workflow, inputs: InputItem[]) => invoke<number>("submit_workflow", { workflow, inputs }),
  cancelJob: (job: number) => invoke<void>("cancel_job", { job }),
  undoJob: (job: number) => invoke<number>("undo_job", { job }),
  listFiles: (paths: string[], accepts: FileKind[]) => invoke<FileEntry[]>("list_files", { paths, accepts }),
  probe: (paths: string[]) => invoke<Probe[]>("probe", { paths }),
  suggest: (paths: string[]) => invoke<Suggestion[]>("suggest", { paths }),
  preview: (slot: string, tool: string, path: string, params: ParamValues) =>
    invoke<Preview>("preview", { slot, tool, path, params }),
  pickFiles: (kinds: FileKind[], multiple = true) => invoke<string[]>("pick_files", { kinds, multiple }),
  pickFolder: () => invoke<string | null>("pick_folder"),
  pickSave: (name: string) => invoke<string | null>("pick_save", { name }),
  saveText: (path: string, text: string) => invoke<void>("save_text", { path, text }),
  readText: (path: string) => invoke<string>("read_text", { path }),
  copyText: (text: string) => invoke<void>("copy_text", { text }),
  setSettings: (settings: Settings) => invoke<Settings>("set_settings", { settings }),
  setFavorites: (tools: string[]) => invoke<void>("set_favorites", { tools }),
  touchRecent: (tool: string) => invoke<string[]>("touch_recent", { tool }),
  savePresets: (presets: Preset[]) => invoke<void>("save_presets", { presets }),
  saveWorkflow: (workflow: Workflow) => invoke<Workflow>("save_workflow", { workflow }),
  deleteWorkflow: (id: string) => invoke<void>("delete_workflow", { id }),
  importWorkflow: (path: string) => invoke<Workflow>("import_workflow", { path }),
  exportWorkflow: (workflow: Workflow, path: string) => invoke<void>("export_workflow", { workflow, path }),
  history: () => invoke<HistoryEntry[]>("history"),
  clearHistory: () => invoke<void>("clear_history"),
  exportSettings: (path: string) => invoke<void>("export_settings", { path }),
  importSettings: (path: string) => invoke<void>("import_settings", { path }),
};

export const onJobEvents = (f: (events: JobEvent[]) => void) => listen<JobEvent[]>("job", (e) => f(e.payload));
export const onOpenFiles = (f: (paths: string[]) => void) => listen<string[]>("open-files", (e) => f(e.payload));
/** Where the launcher sends the main window. `clip` opens the tool with that text, as copied. */
export interface Target {
  tool?: string;
  params?: ParamValues;
  view?: string;
  clip?: string;
}
export const onNavigate = (f: (target: Target) => void) => listen<Target>("navigate", (e) => f(e.payload));

/** URLs served by the app's own protocol: only files the user opened, only rendered bytes. */
const media = (kind: string, query: Record<string, string | number>) =>
  `${convertFileSrc(kind, "xnz")}?${new URLSearchParams(Object.entries(query).map(([k, v]) => [k, String(v)]))}`;
export const thumbUrl = (path: string, size: number) => media("thumb", { path, size });
/** A frame of a video, `at` seconds in. */
export const frameUrl = (path: string, size: number, at: number) => media("frame", { path, size, at: at.toFixed(2) });
/** The sound of a file as a white drawing on transparent. */
export const waveUrl = (path: string, size: number) => media("wave", { path, size });
export const fileUrl = (path: string) => media("file", { path });
export const pageUrl = (path: string, page: number, size: number, password = "") =>
  media("page", { path, page, size, password });
