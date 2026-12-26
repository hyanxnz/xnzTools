import {
  ArrowSquareOut,
  CheckCircle,
  DotsSixVertical,
  File,
  FileArchive,
  FilePdf,
  FileText,
  FilmStrip,
  Folder,
  FolderOpen,
  MinusCircle,
  MusicNote,
  WarningCircle,
  X,
} from "@phosphor-icons/react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useRef, useState } from "react";
import type { ItemState, Job } from "@/app/jobs";
import { toastError } from "@/app/store";
import { bytes, percent } from "@/lib/format";
import { errorText, t } from "@/lib/i18n";
import { call, thumbUrl } from "@/lib/ipc";
import type { FileEntry, FileKind } from "@/lib/types";
import { IconButton, Progress } from "@/ui";

const ROW = 40;
const KIND_ICON: Partial<Record<FileKind, typeof File>> = {
  video: FilmStrip,
  audio: MusicNote,
  pdf: FilePdf,
  archive: FileArchive,
  text: FileText,
  folder: Folder,
};

export function Thumb({ file, size = 28 }: { file: FileEntry; size?: number }) {
  const [broken, setBroken] = useState(false);
  const Icon = KIND_ICON[file.kind] ?? File;
  const visual = ["image", "svg", "video", "pdf"].includes(file.kind) && !broken;
  return (
    <span className="thumb" style={{ width: size, height: size }}>
      {visual ? (
        <img
          src={thumbUrl(file.path, size * 2)}
          alt=""
          loading="lazy"
          draggable={false}
          onError={() => setBroken(true)}
        />
      ) : (
        <Icon size={size * 0.6} />
      )}
    </span>
  );
}

export const reveal = (path: string) => call("shell.reveal", { path }).catch(toastError);
export const openPath = (path: string) => call("shell.open", { path }).catch(toastError);

/** Output size drawn against the original: the shorter the bar, the more was saved. */
function SizeBar({ before, after }: { before: number; after: number }) {
  const ratio = after / Math.max(1, before);
  return (
    <span className="sizebar" aria-hidden>
      <span style={{ width: `${Math.min(100, ratio * 100)}%` }} data-grew={ratio > 1 || undefined} />
    </span>
  );
}

function Result({ file, item }: { file: FileEntry; item?: ItemState }) {
  if (!item || item.status === "waiting") return item ? <span className="faint">{t("ui.waiting")}</span> : null;
  if (item.status === "running") return <Progress value={item.progress} label={file.name} />;
  if (item.status === "failed")
    return (
      <span className="row err-text" data-tip={item.error?.detail} style={{ gap: 5 }}>
        <WarningCircle size={14} />
        <span className="ellipsis">{errorText(item.error ?? { code: "internal" })}</span>
      </span>
    );
  if (item.status === "skipped")
    return (
      <span className="row faint" style={{ gap: 5 }}>
        <MinusCircle size={14} />
        {t("ui.skipped")}
      </span>
    );
  const size = item.outputs.reduce((n, o) => n + o.size, 0);
  const note = item.note ? t(`note.${item.note.code}`, item.note.args) : null;
  return (
    <span className="row result" style={{ gap: 8 }} data-tip={note ?? undefined}>
      <CheckCircle size={14} color="var(--ok)" />
      {note && <span className="ellipsis faint grow">{note}</span>}
      {item.outputs.length > 1 && <span className="faint">{t("ui.n_files", { n: item.outputs.length })}</span>}
      {item.outputs.length === 1 && file.size > 0 && !note && (
        <>
          <SizeBar before={file.size} after={size} />
          <span className="num" style={{ width: 52 }}>
            {percent(size / file.size - 1).replace(/^(?=[1-9])/, "+")}
          </span>
        </>
      )}
      {size > 0 && (
        <span className="num" style={{ width: 66 }}>
          {bytes(size)}
        </span>
      )}
    </span>
  );
}

export function FileTable({
  files,
  selected,
  onSelect,
  onRemove,
  onMove,
  job,
}: {
  files: FileEntry[];
  selected: number;
  onSelect: (i: number) => void;
  onRemove: (i: number) => void;
  /** Present when order matters (merging): enables dragging and Alt+arrows. */
  onMove?: (from: number, to: number) => void;
  job?: Job;
}) {
  const scroller = useRef<HTMLDivElement>(null);
  const [drag, setDrag] = useState<{ from: number; to: number } | null>(null);
  const rows = useVirtualizer({
    count: files.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW,
    overscan: 8,
  });

  const keys = (e: React.KeyboardEvent) => {
    const jump = {
      ArrowDown: selected + 1,
      ArrowUp: selected - 1,
      Home: 0,
      End: files.length - 1,
      PageDown: selected + 10,
      PageUp: selected - 10,
    }[e.key];
    if (e.key === "Delete") return onRemove(selected);
    if (jump === undefined) return;
    e.preventDefault();
    const to = Math.min(files.length - 1, Math.max(0, jump));
    if (e.altKey && onMove) onMove(selected, to);
    onSelect(to);
    rows.scrollToIndex(to);
  };
  const startDrag = (e: React.PointerEvent, from: number) => {
    if (!onMove) return;
    e.preventDefault();
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    let to = from;
    const at = (y: number) => {
      const s = scroller.current;
      if (!s) return from;
      return Math.min(
        files.length - 1,
        Math.max(0, Math.floor((y - s.getBoundingClientRect().top + s.scrollTop) / ROW)),
      );
    };
    const move = (m: PointerEvent) => {
      to = at(m.clientY);
      setDrag({ from, to });
    };
    el.addEventListener("pointermove", move);
    el.addEventListener(
      "lostpointercapture",
      () => {
        el.removeEventListener("pointermove", move);
        setDrag(null);
        if (to !== from) {
          onMove(from, to);
          onSelect(to);
        }
      },
      { once: true },
    );
  };

  return (
    <div
      ref={scroller}
      className="file-table scroll"
      role="listbox"
      tabIndex={0}
      aria-label={t("ui.files")}
      aria-activedescendant={`f-${selected}`}
      onKeyDown={keys}
    >
      <div style={{ height: rows.getTotalSize(), position: "relative" }}>
        {rows.getVirtualItems().map((v) => {
          const f = files[v.index]!;
          const i = job?.index.get(f.path);
          const item = i === undefined ? undefined : job?.items[i];
          const out = item?.outputs[0]?.path;
          return (
            // biome-ignore lint/a11y/useKeyWithClickEvents: the list around it handles the keys
            <div
              key={f.path}
              id={`f-${v.index}`}
              role="option"
              aria-selected={v.index === selected}
              className="file-row"
              data-drop={drag?.to === v.index ? (drag.to > drag.from ? "after" : "before") : undefined}
              data-dragged={drag?.from === v.index || undefined}
              style={{ transform: `translateY(${v.start}px)`, height: ROW }}
              onClick={() => onSelect(v.index)}
              onDoubleClick={() => openPath(out ?? f.path)}
            >
              {onMove && (
                <span className="grip" onPointerDown={(e) => startDrag(e, v.index)}>
                  <DotsSixVertical size={14} />
                </span>
              )}
              <Thumb file={f} />
              <span className="file-name">
                <span className="ellipsis">{f.name}</span>
                <span className="ellipsis faint tail">{f.dir}</span>
              </span>
              <span className="num faint">{f.kind === "folder" ? "" : bytes(f.size)}</span>
              <span className="file-result">
                <Result file={f} item={item} />
              </span>
              <span className="file-actions">
                {out && (
                  <IconButton
                    small
                    label={t("ui.open")}
                    icon={<ArrowSquareOut size={14} />}
                    onClick={() => openPath(out)}
                  />
                )}
                <IconButton
                  small
                  label={t(out ? "ui.reveal_result" : "ui.reveal")}
                  icon={<FolderOpen size={14} />}
                  onClick={() => reveal(out ?? f.path)}
                />
                {(!job || job.summary) && (
                  <IconButton
                    small
                    label={t("ui.remove_from_list")}
                    icon={<X size={14} />}
                    onClick={(e) => {
                      e.stopPropagation();
                      onRemove(v.index);
                    }}
                  />
                )}
              </span>
            </div>
          );
        })}
      </div>
    </div>
  );
}
