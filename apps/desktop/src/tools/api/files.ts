// Types of the calls in crates/files. Paths are absolute; dates are ms since 1970; sizes are bytes.
// Reason codes have text under `files.reason.<code>`.

/** Something left out, and why. */
export interface Skipped {
  path: string;
  reason: string;
  detail?: string;
}

export type RenamePlace = "start" | "end" | "position";

/** Applied in order, to the name without its extension (`extension` and `template` can change that too). */
export type RenameRule =
  | {
      type: "replace";
      find: string;
      with?: string;
      regex?: boolean;
      case_sensitive?: boolean /** Default true. */;
      all?: boolean;
    }
  /** `text` may hold tokens. `at` counts characters from 0 and is for `position`. Default place: end. */
  | { type: "insert"; text: string; place?: RenamePlace; at?: number }
  | { type: "remove"; from?: number; count: number; from_end?: boolean }
  | { type: "case"; mode: "lower" | "upper" | "title" | "sentence" }
  /** Defaults: start 1, step 1, no padding, at the end, separator "-". */
  | {
      type: "number";
      start?: number;
      step?: number;
      padding?: number;
      place?: RenamePlace;
      at?: number;
      separator?: string;
      per_folder?: boolean;
    }
  /** `format` uses YYYY YY MM DD HH mm ss. Defaults: modified, YYYY-MM-DD, at the end, separator "-". */
  | { type: "date"; of?: "modified" | "created"; format?: string; place?: RenamePlace; at?: number; separator?: string }
  | { type: "extension"; mode: "lower" | "upper" | "replace"; to?: string }
  | {
      type: "cleanup" /** Default true. */;
      trim?: boolean;
      spaces?: "keep" | "underscore" | "dash" | "remove";
      remove_accents?: boolean;
    }
  /** Tokens: {name} {ext} {parent} {n} {n:3} {date} {date:YYYY-MM}. */
  | { type: "template"; pattern: string };

/** `files.rename_plan`: the new names, without touching anything. */
export interface RenamePlanArgs {
  paths: string[];
  rules: RenameRule[];
}
export interface RenamePlanResult {
  items: { path: string; new_name: string; status: "ok" | "unchanged" | "conflict" | "invalid"; reason?: string }[];
  /** How many will be renamed. */
  ok: number;
  /** How many conflict or are invalid. Applying is refused unless this is 0. */
  problems: number;
}

/** `files.rename_apply`: plans again and renames everything, or nothing. */
export type RenameApplyArgs = RenamePlanArgs;
export interface RenameApplyResult {
  journal_id: string;
  renamed: number;
}

/** `files.undo_moves`: puts files of a rename or organize back. What was skipped can be tried again. */
export interface UndoMovesArgs {
  journal_id: string;
}
export interface UndoMovesResult {
  restored: number;
  skipped: Skipped[];
}

/** `files.journals`: the last 50 renames and organizes, newest first. Takes `{}`. */
export type JournalsArgs = Record<string, never>;
export interface JournalsResult {
  items: {
    journal_id: string;
    kind: "rename" | "organize";
    created: number;
    count: number;
    folder: string | null;
    can_undo: boolean;
    /** The app was closed in the middle of it; undoing cleans up. */
    interrupted: boolean;
  }[];
}

/** `files.duplicates`: groups of files with identical content. */
export interface DuplicatesArgs {
  paths: string[];
  min_size?: number;
  /** Like `*.jpg`, `node_modules` or `sub/*.txt`. */
  include_patterns?: string[];
  exclude_patterns?: string[];
}
export interface DuplicatesResult {
  /** Most wasted space first, at most 10 000. */
  groups: DuplicateGroup[];
  total_groups: number;
  wasted_bytes: number;
  scanned: number;
  /** At most 1000 of `skipped_count`. */
  skipped: Skipped[];
  skipped_count: number;
}
export interface DuplicateGroup {
  size: number;
  hash: string;
  files: { path: string; modified: number | null }[];
}
export type DuplicatesProgress =
  { phase: "scan"; files: number } | { phase: "probe" | "hash"; done: number; total: number };

/** `files.trash`: moves files or folders to the recycle bin. */
export interface TrashArgs {
  paths: string[];
  /** Always pass the groups for duplicates: refuses to remove every copy and compares contents again first. */
  keep_check?: { files: (string | { path: string })[] }[];
  /** For `files.empty`: leaves anything that is no longer empty. */
  only_if_empty?: boolean;
}
export interface TrashResult {
  trashed: string[];
  skipped: Skipped[];
  freed_bytes: number;
}
export interface TrashProgress {
  done: number;
  total: number;
}

export type OrganizeLabel = "documents" | "images" | "videos" | "audio" | "archives" | "fonts" | "code" | "others";

/** `files.organize_plan`: where each loose file would go, without touching anything. */
export interface OrganizeArgs {
  folder: string;
  scheme: "by_type" | "by_date" | "by_extension" | "rules";
  /** The first rule that matches wins. All conditions given must hold. */
  rules?: {
    match: { exts?: string[]; pattern?: string; min_size?: number; max_size?: number; older_days?: number };
    /** Relative to `folder`, like `Work/PDF`. */
    dest: string;
  }[];
  recursive?: boolean;
  /** For `by_date`. Default: month. */
  date_folders?: "year" | "month";
  /** Folder names in the user's language: see `files.organize.label.<key>`. */
  labels?: Partial<Record<OrganizeLabel, string>>;
  /** Apply only: `from` of the moves left checked. */
  only?: string[];
}
export interface OrganizePlanResult {
  /** `numbered`: the name changed to `name (2)` because it was taken. */
  moves: { from: string; to: string; size: number; numbered: boolean }[];
  skipped: Skipped[];
  /** Relative to the folder. */
  new_folders: string[];
}

/** `files.organize_apply`: plans again and moves. Undo with `files.undo_moves`. */
export interface OrganizeApplyResult {
  journal_id: string;
  moved: number;
  skipped: Skipped[];
}

/** `files.compare`: two files, byte by byte. */
export interface CompareArgs {
  a: string;
  b: string;
}
export interface CompareResult {
  identical: boolean;
  /** Both paths lead to one file on disk. */
  same_file: boolean;
  size_a: number;
  size_b: number;
  sha256_a: string;
  sha256_b: string;
  /** Offset in bytes. */
  first_difference: number | null;
  /** Up to 96 bytes of each side as hex, starting at `offset`. */
  context: { offset: number; a: string; b: string } | null;
}
export interface CompareProgress {
  done: number;
  total: number;
}

/** `files.compare_folders`: what differs between two folders, subfolders included. */
export interface CompareFoldersArgs {
  a: string;
  b: string;
  /** Default: size_date. */
  by?: "size_date" | "content";
  exclude_patterns?: string[];
}
export interface CompareFoldersResult {
  entries: {
    rel: string;
    status: "only_a" | "only_b" | "different" | "same";
    size_a: number | null;
    size_b: number | null;
    modified_a: number | null;
    modified_b: number | null;
  }[];
  counts: { only_a: number; only_b: number; different: number; same: number };
  /** Only the first 100 000 entries are listed, differences first. */
  truncated: boolean;
  /** Pairs that could not be read count as different and are listed here. */
  skipped: Skipped[];
}
export type CompareFoldersProgress =
  { phase: "scan"; files: number } | { phase: "compare"; done: number; total: number };

export type HashAlgorithm = "md5" | "sha1" | "sha256" | "sha512" | "blake3" | "crc32";

/** `files.hash`: checksums of files, and of all files in folders, reading each one once. */
export interface HashArgs {
  paths: string[];
  algorithms: HashAlgorithm[];
}
export interface HashResult {
  files: {
    path: string;
    size: number;
    hashes: Partial<Record<HashAlgorithm, string>>;
    /** Present when the file could not be read. */
    error?: { code: string; detail: string };
  }[];
  skipped: Skipped[];
}
/** Bytes. Also the progress of `files.verify`. */
export interface HashProgress {
  done: number;
  total: number;
}

/** `files.verify`: checks the files listed in a .sha256, .md5, .sfv, SHA256SUMS or similar. */
export interface VerifyArgs {
  path: string;
}
export type VerifyStatus = "ok" | "mismatch" | "missing" | "unreadable" | "unsafe";
export interface VerifyResult {
  entries: { name: string; algorithm: HashAlgorithm; status: VerifyStatus; expected: string; actual?: string }[];
  counts: Record<VerifyStatus, number>;
}

/** `files.disk_usage`: a size tree. For more detail, call again on a subfolder. */
export interface DiskUsageArgs {
  path: string;
  /** Levels, 1 to 8. Default 3. */
  depth?: number;
}
export interface UsageNode {
  name: string;
  path: string;
  size: number;
  files: number;
  dirs: number;
  is_file: boolean;
  /** The 40 largest, largest first. Missing for files and for folders not opened up. */
  children?: UsageNode[];
  /** What `children` leaves out. */
  rest?: { items: number; size: number };
}
export interface DiskUsageResult {
  tree: UsageNode;
  /** The top 100. */
  largest_files: { path: string; size: number }[];
  /** Largest first; `ext` is "" for files without one. */
  by_extension: { ext: string; files: number; size: number }[];
  other_extensions: { files: number; size: number };
  /** Not on this disk, so not part of any size above. */
  cloud_only: { files: number; size: number };
  links: number;
  /** Folders without access. The first 100 are in `skipped`. */
  unreadable: number;
  skipped: Skipped[];
}
export interface DiskUsageProgress {
  files: number;
  bytes: number;
  path: string;
}

/** `files.empty`: empty folders and zero-byte files. Remove with `files.trash` and `only_if_empty`. */
export interface EmptyArgs {
  path: string;
}
export interface EmptyResult {
  /** Only the topmost of nested empty folders; `folders_inside` counts the others. */
  folders: { path: string; folders_inside: number }[];
  files: string[];
  scanned: number;
  truncated: boolean;
  skipped: Skipped[];
}
export interface EmptyProgress {
  files: number;
}

/** `files.to_base64`: a file of up to 20 MB as text. */
export interface ToBase64Args {
  path: string;
  data_uri?: boolean;
}
export interface ToBase64Result {
  text: string;
  mime: string;
  size: number;
}

/** `files.from_base64`: writes the decoded text or data URI to a new file; never overwrites. */
export interface FromBase64Args {
  text: string;
  path: string;
}
export interface FromBase64Result {
  path: string;
  size: number;
  /** Recognized from the content, to suggest a better extension. */
  mime: string | null;
  extension: string | null;
}

/** Report of the `files.info` tool. Labels and group keys: `files.info.r.<key>`. */
export interface FileInfoReport {
  groups: {
    key: string;
    rows: {
      label: string;
      value: string | number | boolean;
      /** `code` values are also translated through `files.info.r.<value>`. */
      format: "text" | "mono" | "bytes" | "number" | "datetime" | "bool" | "code";
      warning?: boolean;
    }[];
  }[];
}
