import { FolderOpen, Stop } from "@phosphor-icons/react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { type ReactNode, useRef } from "react";
import { t } from "@/lib/i18n";
import { ipc } from "@/lib/ipc";
import type { FileEntry, FileKind } from "@/lib/types";
import { Button } from "@/ui";

export const baseName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;
export const dirName = (path: string) => path.replace(/[\\/][^\\/]*$/, "");
/** A path chosen on a dedicated screen, as an entry of its bench. */
export const entryOf = (path: string, kind: FileKind = "any"): FileEntry => {
  const name = baseName(path);
  return { path, name, dir: dirName(path), ext: /\.([^.]+)$/.exec(name)?.[1]?.toLowerCase() ?? "", size: 0, kind };
};
/** `path` as seen from `root`. */
export const relative = (path: string, root: string) =>
  path.toLowerCase().startsWith(root.toLowerCase())
    ? path.slice(root.length).replace(/^[\\/]+/, "") || baseName(path)
    : path;
export const dateTime = (ms: number | null, lang: string) =>
  ms === null ? "" : new Date(ms).toLocaleString(lang, { dateStyle: "short", timeStyle: "short" });

/** Only the rows on screen exist, so a hundred thousand of them scroll as well as ten. */
export function Rows<T>({
  items,
  height = 32,
  row,
  label,
  className = "",
}: {
  items: T[];
  height?: number | ((item: T) => number);
  row: (item: T, index: number) => ReactNode;
  label: string;
  className?: string;
}) {
  const box = useRef<HTMLDivElement>(null);
  const v = useVirtualizer({
    count: items.length,
    getScrollElement: () => box.current,
    estimateSize: (i) => (typeof height === "number" ? height : height(items[i]!)),
    overscan: 10,
  });
  return (
    <div ref={box} className={`rows scroll ${className}`} role="list" aria-label={label}>
      <div style={{ height: v.getTotalSize(), position: "relative" }}>
        {v.getVirtualItems().map((r) => (
          <div
            key={r.key}
            role="listitem"
            className="v-row"
            style={{ height: r.size, transform: `translateY(${r.start}px)` }}
          >
            {row(items[r.index]!, r.index)}
          </div>
        ))}
      </div>
    </div>
  );
}

/** One file or folder, chosen or dropped. */
export function PathField({
  value,
  onChange,
  label,
  folder,
  kinds = [],
}: {
  value: string;
  onChange: (path: string) => void;
  label: string;
  folder?: boolean;
  kinds?: FileKind[];
}) {
  const pick = async () => {
    const path = folder ? await ipc.pickFolder() : (await ipc.pickFiles(kinds, false))[0];
    if (path) onChange(path);
  };
  return (
    <div className="stack path-field" style={{ gap: 5 }}>
      <span className="field-label">{label}</span>
      <button
        type="button"
        className="input path-button"
        aria-label={`${label}: ${value || t("ui.choose")}`}
        data-tip={value || undefined}
        onClick={pick}
      >
        <FolderOpen size={15} />
        <span className={`ellipsis grow ${value ? "" : "faint"}`}>{value ? baseName(value) : t("ui.choose")}</span>
        {value && <span className="faint ellipsis path-dir">{dirName(value)}</span>}
      </button>
    </div>
  );
}

/** Shown while a call runs: what it is doing, how far, and a way out. */
export function Working({ text, value, onCancel }: { text: string; value?: number; onCancel: () => void }) {
  return (
    <div className="working" role="status">
      <div className="progress" data-unknown={value === undefined || undefined}>
        <span style={value === undefined ? undefined : { scale: `${Math.min(1, value)} 1` }} />
      </div>
      <span className="grow num dim ellipsis">{text}</span>
      <Button small icon={<Stop size={13} weight="fill" />} onClick={onCancel}>
        {t("ui.cancel")}
      </Button>
    </div>
  );
}

export function Check({
  checked,
  onChange,
  label,
  disabled,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  label: string;
  disabled?: boolean;
}) {
  return (
    <input
      type="checkbox"
      className="check-box"
      aria-label={label}
      checked={checked}
      disabled={disabled}
      onChange={(e) => onChange(e.target.checked)}
    />
  );
}

/** Result area before there is a result. */
export const Blank = ({ title, children }: { title: string; children?: ReactNode }) => (
  <div className="blank">
    <h2>{title}</h2>
    {children && <p className="dim">{children}</p>}
  </div>
);
