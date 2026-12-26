import { create } from "zustand";
import { errorText, getLang, type Lang, setLang, t } from "@/lib/i18n";
import { ipc, toError } from "@/lib/ipc";
import type {
  AppError,
  Bootstrap,
  Category,
  FileEntry,
  FileKind,
  OutputOptions,
  ParamValues,
  Preset,
  Settings,
  ToolSpec,
  Workflow,
} from "@/lib/types";

export type Route =
  | { view: "home" }
  | { view: "category"; id: Category }
  | { view: "tool"; id: string }
  | { view: "workflows" }
  | { view: "workflow"; id: string }
  | { view: "activity" }
  | { view: "settings" };

export interface Toast {
  id: number;
  text: string;
  tone: "ok" | "err";
  detail?: string;
  action?: { label: string; run: () => void };
}

export interface Bench {
  files: FileEntry[];
  selected: number;
  params: ParamValues;
  output: OutputOptions;
  job: number | null;
  error: AppError | null;
}

interface State {
  boot: Bootstrap;
  tools: Map<string, ToolSpec>;
  route: Route;
  past: Route[];
  future: Route[];
  settings: Settings;
  favorites: string[];
  recents: string[];
  presets: Preset[];
  workflows: Workflow[];
  toasts: Toast[];
  palette: boolean;
  dragging: boolean;
  /** Files waiting on the home screen for the user to pick what to do with them. */
  /** The sidebar was opened by hand in a narrow window. */
  peek: boolean;
  dropped: FileEntry[];
  benches: Record<string, Bench>;
  /** Free-form state of dedicated screens, so switching tools never loses work. */
  tool: Record<string, unknown>;
}

export const useApp = create<State>(() => ({
  boot: undefined as unknown as Bootstrap,
  tools: new Map(),
  route: { view: "home" },
  past: [],
  future: [],
  settings: undefined as unknown as Settings,
  favorites: [],
  recents: [],
  presets: [],
  workflows: [],
  toasts: [],
  palette: false,
  dragging: false,
  peek: false,
  dropped: [],
  benches: {},
  tool: {},
}));

const { getState: get, setState: set } = useApp;

const same = (a: Route, b: Route) => a.view === b.view && ("id" in a ? a.id : "") === ("id" in b ? b.id : "");

export function go(route: Route) {
  const { route: now, past } = get();
  set({ palette: false });
  if (same(now, route)) return;
  set({ route, past: [...past.slice(-50), now], future: [] });
  if (route.view === "tool") void ipc.touchRecent(route.id).then((recents) => set({ recents }));
}
export function goBack() {
  const { past, route, future } = get();
  const prev = past.at(-1);
  if (prev) set({ route: prev, past: past.slice(0, -1), future: [route, ...future] });
}
export function goForward() {
  const { past, route, future } = get();
  const next = future[0];
  if (next) set({ route: next, past: [...past, route], future: future.slice(1) });
}

let toastId = 0;
export function toast(text: string, opts: Partial<Omit<Toast, "id" | "text">> = {}) {
  const id = ++toastId;
  set((s) => ({ toasts: [...s.toasts.slice(-3), { id, text, tone: "ok", ...opts }] }));
  // Errors and anything with an action stay long enough to be read and acted on.
  setTimeout(() => dismissToast(id), opts.tone === "err" || opts.action ? 9000 : 3500);
}
export const dismissToast = (id: number) => set((s) => ({ toasts: s.toasts.filter((x) => x.id !== id) }));
export function toastError(e: unknown) {
  const err = toError(e);
  if (err.code !== "cancelled") toast(errorText(err), { tone: "err", detail: err.detail });
}

const dark = matchMedia("(prefers-color-scheme: dark)");
export function applyTheme() {
  const { theme } = get().settings;
  document.documentElement.dataset.theme = theme === "auto" ? (dark.matches ? "dark" : "light") : theme;
}
dark.addEventListener("change", () => get().settings && applyTheme());

export const resolveLang = (s: Settings, system: string): Lang =>
  s.lang !== "auto" ? s.lang : system.toLowerCase().startsWith("pt") ? "pt-BR" : "en";

export async function start() {
  const boot = await ipc.bootstrap();
  set({
    boot,
    tools: new Map(boot.tools.map((x) => [x.id, x])),
    settings: boot.settings,
    favorites: boot.favorites,
    recents: boot.recents,
    presets: boot.presets,
    workflows: boot.workflows,
  });
  applyTheme();
  await setLang(resolveLang(boot.settings, boot.system_lang));
  return boot;
}

export async function updateSettings(patch: Partial<Settings>) {
  const settings = { ...get().settings, ...patch };
  set({ settings });
  applyTheme();
  try {
    set({ settings: await ipc.setSettings(settings) });
    if (patch.lang) await setLang(resolveLang(settings, get().boot.system_lang));
  } catch (e) {
    toastError(e);
  }
}

export function toggleFavorite(id: string) {
  const favorites = get().favorites.includes(id) ? get().favorites.filter((x) => x !== id) : [...get().favorites, id];
  set({ favorites });
  void ipc.setFavorites(favorites).catch(toastError);
}

/** Tools that write words (dates in full, made-up names) start in the language of the app. */
export const defaults = (spec: ToolSpec): ParamValues =>
  Object.fromEntries(spec.params.map((p) => [p.key, p.key === "locale" ? getLang() : p.default]));

const freshBench = (spec: ToolSpec): Bench => ({
  files: [],
  selected: 0,
  params: defaults(spec),
  output: { ...get().settings.output },
  job: null,
  error: null,
});
export function benchOf(id: string): Bench {
  const spec = get().tools.get(id);
  if (!spec) throw new Error(`unknown tool ${id}`);
  return get().benches[id] ?? freshBench(spec);
}
export function patchBench(id: string, patch: Partial<Bench>) {
  set((s) => ({ benches: { ...s.benches, [id]: { ...benchOf(id), ...patch } } }));
}
export const useBench = (id: string) => useApp((s) => s.benches[id]) ?? benchOf(id);

/** State of a dedicated screen, kept while the app is open. */
export function useToolState<T>(id: string, initial: T): [T, (patch: Partial<T> | ((s: T) => Partial<T>)) => void] {
  // A tool opened from the clipboard has only its text filled in.
  const value = { ...initial, ...(useApp((s) => s.tool[id]) as Partial<T> | undefined) };
  const update = (patch: Partial<T> | ((s: T) => Partial<T>)) =>
    set((s) => {
      const now = { ...initial, ...(s.tool[id] as Partial<T> | undefined) };
      return { tool: { ...s.tool, [id]: { ...now, ...(typeof patch === "function" ? patch(now) : patch) } } };
    });
  return [value, update];
}

/** Opens a tool, optionally preset, optionally with files. */
export async function openTool(id: string, opts: { params?: ParamValues; paths?: string[]; files?: FileEntry[] } = {}) {
  const spec = get().tools.get(id);
  if (!spec) return;
  if (opts.params && Object.keys(opts.params).length)
    patchBench(id, { params: { ...benchOf(id).params, ...opts.params } });
  if (opts.files) patchBench(id, { files: opts.files, selected: 0, job: null });
  go({ view: "tool", id });
  if (opts.paths) await addFiles(id, opts.paths);
}

export async function addFiles(id: string, paths: string[]) {
  const spec = get().tools.get(id);
  if (!spec || !paths.length) return;
  try {
    const found = await ipc.listFiles(paths, spec.accepts);
    const have = new Set(benchOf(id).files.map((f) => f.path));
    const files = [...benchOf(id).files, ...found.filter((f) => !have.has(f.path))];
    if (!found.length) toast(t("ui.none_accepted"), { tone: "err" });
    else patchBench(id, { files, job: null, error: null });
  } catch (e) {
    toastError(e);
  }
}

export interface FlowState {
  files: FileEntry[];
  selected: number;
  job: number | null;
}
export const EMPTY_FLOW: FlowState = { files: [], selected: 0, job: null };
/** Files are kept across workflows, so the same batch can go through more than one. */
export function addWorkflowFiles(files: FileEntry[]) {
  set((s) => {
    const now = (s.tool.workflow as FlowState | undefined) ?? EMPTY_FLOW;
    const have = new Set(now.files.map((f) => f.path));
    return {
      tool: {
        ...s.tool,
        workflow: { ...now, job: null, files: [...now.files, ...files.filter((f) => !have.has(f.path))] },
      },
    };
  });
}

const ANY: FileKind[] = [];
/** Smart Drop: on a tool that takes these files they go straight in; anywhere else, suggest. */
export async function receive(paths: string[]) {
  const { route, tools } = get();
  try {
    // A workflow takes whatever is inside the folders.
    if (route.view === "workflow") return addWorkflowFiles(await ipc.listFiles(paths, ["any"]));
    const files = await ipc.listFiles(paths, ANY);
    const spec = route.view === "tool" ? tools.get(route.id) : undefined;
    const takes = (k: FileKind) => spec?.accepts.some((a) => a === k || (a === "any" && k !== "folder"));
    // Tools that take folders want the folder itself, not what is inside.
    if (spec && (files.some((f) => takes(f.kind)) || spec.accepts.includes("folder")))
      return await addFiles(spec.id, paths);
    if (!files.length) return toast(t("ui.none_found"), { tone: "err" });
    set({ dropped: files });
    go({ view: "home" });
  } catch (e) {
    toastError(e);
  }
}
