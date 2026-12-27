/** Mirrors of the Rust contract in `crates/core`. */

export type Category =
  "image" | "video" | "audio" | "pdf" | "files" | "dev" | "text" | "design" | "network" | "general";
export type FileKind =
  "image" | "svg" | "video" | "audio" | "pdf" | "archive" | "subtitle" | "font" | "text" | "folder" | "any";
export type ParamValue = string | number | boolean;
export type ParamValues = Record<string, ParamValue>;

export interface Param {
  key: string;
  type: "bool" | "int" | "float" | "text" | "select" | "color" | "size" | "file" | "time" | "pages" | "password";
  default: ParamValue;
  when?: [string, ParamValue[]][];
  advanced: boolean;
  required: boolean;
  min?: number;
  max?: number;
  step?: number;
  unit?: string | null;
  options?: string[];
  multiline?: boolean;
  kinds?: FileKind[];
}

export interface ToolSpec {
  id: string;
  category: Category;
  surface: "files" | "text" | "custom";
  arity: "each" | "collect";
  accepts: FileKind[];
  produces: "same" | "report" | { kind: FileKind };
  params: Param[];
  cost: "cpu" | "heavy" | "io";
  requires: "ffmpeg"[];
  network: boolean;
  suffix: string;
  chainable: boolean;
  live_preview: boolean;
  min_inputs: number;
  takes_input: boolean;
}

export interface AppError {
  code: string;
  detail: string;
  param?: string;
  /** File at fault, when a tool that takes several at once fails because of one. */
  file?: string;
}

export interface InputItem {
  path: string;
  base?: string;
}

export interface FileEntry extends InputItem {
  name: string;
  dir: string;
  size: number;
  kind: FileKind;
  ext: string;
}

export interface Probe {
  width?: number;
  height?: number;
  duration?: number;
  pages?: number;
  animated?: boolean;
}

export type Conflict = "rename" | "overwrite" | "skip";

export interface OutputOptions {
  dir: string | null;
  subfolder: string | null;
  pattern: string;
  conflict: Conflict;
  replace_original: boolean;
}

export interface OutFile {
  path: string;
  size: number;
}

export interface Note {
  code: string;
  args?: Record<string, string>;
}

export interface JobSummary {
  done: number;
  failed: number;
  skipped: number;
  cancelled: boolean;
  bytes_in: number;
  bytes_out: number;
  ms: number;
  outputs: OutFile[];
  reports: unknown[];
  errors: [number, AppError][];
  can_undo: boolean;
}

export type JobEvent =
  | { type: "queued"; job: number; tool: string; total: number }
  | { type: "item_started"; job: number; index: number }
  | { type: "item_progress"; job: number; index: number; value: number }
  | {
      type: "item_done";
      job: number;
      index: number;
      outputs: OutFile[];
      bytes_in: number;
      ms: number;
      report: unknown;
      note: Note | null;
    }
  | { type: "item_skipped"; job: number; index: number }
  | { type: "item_failed"; job: number; index: number; error: AppError }
  | { type: "finished"; job: number; summary: JobSummary };

export interface Diagnostic {
  line: number;
  column: number;
  message: string;
}

export interface Fact {
  key: string;
  value: string;
}

export interface TextOut {
  text: string;
  lang: string | null;
  facts: Fact[];
  diagnostics: Diagnostic[];
}

export interface Preview {
  url: string;
  size: number;
  width: number;
  height: number;
  note: Note | null;
}

export interface Step {
  tool: string;
  params: ParamValues;
  enabled: boolean;
}

export interface Workflow {
  id: string;
  name: string;
  steps: Step[];
  output: OutputOptions;
}

export interface Preset {
  id: string;
  tool: string;
  name: string;
  params: ParamValues;
  /** Shipped with the app: `name` is a translation key, and it can't be edited. */
  builtin?: boolean;
  source?: string;
  verified?: string;
}

export interface Suggestion {
  tool: string;
  params: ParamValues;
  /** Translation key explaining why, e.g. `suggest.heic`. */
  reason: string | null;
}

export interface Settings {
  theme: "auto" | "light" | "dark";
  lang: "auto" | "pt-BR" | "en";
  sidebar: boolean;
  shortcut: string;
  tray: boolean;
  read_clipboard: boolean;
  history: boolean;
  history_limit: number;
  /** Shortcuts the user changed, by command id. */
  keys: Record<string, string>;
  output: OutputOptions;
}

export interface HistoryEntry {
  /** Set for workflows, whose `tool` is the workflow id, empty when it was never saved. */
  name?: string;
  tool: string;
  at: number;
  files: string[];
  count: number;
  done: number;
  failed: number;
  bytes_in: number;
  bytes_out: number;
  /** What was used, without passwords, so the same thing can be done again. */
  params: ParamValues;
  output_dir: string | null;
}

export interface Bootstrap {
  version: string;
  portable: boolean;
  data_dir: string;
  system_lang: string;
  tools: ToolSpec[];
  settings: Settings;
  favorites: string[];
  recents: string[];
  presets: Preset[];
  workflows: Workflow[];
  templates: Workflow[];
  open: string[];
}
