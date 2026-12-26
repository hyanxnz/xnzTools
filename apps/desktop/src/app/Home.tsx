import { ArrowRight, ClipboardText, FolderPlus, Plus, X } from "@phosphor-icons/react";
import { useEffect, useMemo, useState } from "react";
import { bytes } from "@/lib/format";
import { t, toolDesc, toolName } from "@/lib/i18n";
import { ipc } from "@/lib/ipc";
import type { FileKind, ParamValues, Suggestion, ToolSpec } from "@/lib/types";
import { Button, IconButton } from "@/ui";
import { Thumb } from "@/workbench/FileTable";
import { openDetected, takeImage, useClipboard } from "./clipboard";
import { iconOf } from "./icons";
import { openTool, receive, toastError, useApp } from "./store";
import { ToolList } from "./ToolList";

/** Plain-language starting points: the situation, not the tool's name. */
const INTENTS: { key: string; tool: string; params?: ParamValues }[] = [
  { key: "photo_1mb", tool: "image.compress", params: { mode: "max_size", max_size: 1_000_000 } },
  { key: "pdf_smaller", tool: "pdf.compress" },
  { key: "video_discord", tool: "video.platform", params: { platform: "discord_free" } },
  { key: "join_pdfs", tool: "pdf.merge" },
  { key: "text_from_photo", tool: "image.ocr" },
  { key: "sticker", tool: "image.platform", params: { platform: "whatsapp_sticker" } },
  { key: "rename_many", tool: "files.rename" },
  { key: "duplicates", tool: "files.duplicates" },
];

function Clipboard() {
  const clip = useClipboard();
  if (!clip) return null;
  const { paths, text, tools, image } = clip;
  return (
    <section className="clip" aria-label={t("ui.clipboard")}>
      <ClipboardText size={16} />
      <span className="dim">{t("ui.in_clipboard")}</span>
      <span className="mono ellipsis clip-text">
        {image ? t("ui.an_image") : paths.length ? t("ui.n_files", { n: paths.length }) : text.slice(0, 120)}
      </span>
      {paths.length || image ? (
        <Button small onClick={() => (image ? takeImage() : receive(paths))}>
          {t("ui.use_it")}
        </Button>
      ) : (
        tools.slice(0, 3).map((d) => (
          <Button key={d.tool} small onClick={() => openDetected(d, text)}>
            {toolName(d.tool)}
          </Button>
        ))
      )}
    </section>
  );
}

function Dropped() {
  const files = useApp((s) => s.dropped);
  const tools = useApp((s) => s.tools);
  const [ideas, setIdeas] = useState<Suggestion[]>([]);
  useEffect(() => {
    void ipc.suggest(files.map((f) => f.path)).then(setIdeas);
  }, [files]);
  const kinds = useMemo(() => {
    const m = new Map<FileKind, number>();
    for (const f of files) m.set(f.kind, (m.get(f.kind) ?? 0) + 1);
    return [...m];
  }, [files]);
  const total = files.reduce((n, f) => n + f.size, 0);
  const open = async (tool: string, params?: ParamValues) => {
    const spec = tools.get(tool);
    if (!spec) return;
    useApp.setState({ dropped: [] });
    // Tools that work on text get the content of the file.
    const text = files.find((f) => f.kind === "text");
    if (!spec.accepts.length && text) {
      try {
        const content = await ipc.readText(text.path);
        useApp.setState((s) => ({
          tool: { ...s.tool, [tool]: { ...(s.tool[tool] as object), input: content, text: content } },
        }));
      } catch (e) {
        toastError(e);
      }
      return openTool(tool, { params });
    }
    const hasFolder = files.some((f) => f.kind === "folder");
    if (hasFolder) return openTool(tool, { params, paths: files.map((f) => f.path) });
    return openTool(tool, {
      params,
      files: files.filter((f) => spec.accepts.some((a) => a === f.kind || a === "any")),
    });
  };
  const [main, ...rest] = ideas;
  return (
    <div className="dropped">
      <div className="mat dropped-files">
        <div className="dropped-grid">
          {files.slice(0, 12).map((f) => (
            <Thumb key={f.path} file={f} size={files.length === 1 ? 120 : 56} />
          ))}
          {files.length > 12 && <span className="num dim">+{files.length - 12}</span>}
        </div>
        <div className="dropped-sum">
          <strong className="ellipsis">
            {files.length === 1 ? files[0]!.name : t("ui.n_files", { n: files.length })}
          </strong>
          <span className="dim">
            {kinds.length > 1 && `${kinds.map(([k, n]) => `${n} ${t(`kind.${k}`).toLowerCase()}`).join(", ")} · `}
            <span className="num">{bytes(total)}</span>
          </span>
          <Button small icon={<X size={13} />} onClick={() => useApp.setState({ dropped: [] })}>
            {t("ui.discard")}
          </Button>
        </div>
      </div>
      <h2>{t("ui.what_to_do")}</h2>
      <ul className="ideas">
        {[main, ...rest].map((s) => {
          const spec = s && tools.get(s.tool);
          if (!s || !spec) return null;
          const Glyph = iconOf(spec.id, spec.category);
          return (
            <li key={`${s.tool}${s.reason ?? ""}`}>
              <button
                type="button"
                className="tool-open idea"
                autoFocus={s === main}
                onClick={() => open(s.tool, s.params)}
              >
                <Glyph size={20} />
                <span className="tool-text">
                  <span className="tool-name">{toolName(s.tool)}</span>
                  <span className="dim tool-desc">{s.reason ? t(s.reason) : toolDesc(s.tool)}</span>
                </span>
                <ArrowRight size={15} className="faint" />
              </button>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

export function Home() {
  const dropped = useApp((s) => s.dropped);
  const dragging = useApp((s) => s.dragging);
  const tools = useApp((s) => s.tools);
  const favorites = useApp((s) => s.favorites);
  const recents = useApp((s) => s.recents);
  if (dropped.length) return <Dropped />;
  const pick = (ids: string[]) => ids.map((id) => tools.get(id)).filter((x): x is ToolSpec => !!x);
  const recent = pick(recents.filter((r) => !favorites.includes(r))).slice(0, 6);
  return (
    <div className="home scroll">
      <div className="mat home-mat" data-dragging={dragging || undefined}>
        <div className="empty-body">
          <h1>{t("ui.home_title")}</h1>
          <p className="dim">{t("ui.home_sub")}</p>
          <div className="row" style={{ justifyContent: "center", marginTop: 14 }}>
            <Button variant="primary" icon={<Plus size={15} />} onClick={async () => receive(await ipc.pickFiles([]))}>
              {t("ui.choose_files")}
            </Button>
            <IconButton
              variant="default"
              label={t("ui.choose_folder")}
              icon={<FolderPlus size={15} />}
              onClick={async () => {
                const d = await ipc.pickFolder();
                if (d) await receive([d]);
              }}
            />
          </div>
        </div>
      </div>
      <Clipboard />
      <div className="home-cols">
        <section>
          <h2>{t(recent.length ? "ui.recent" : "ui.start_with")}</h2>
          {recent.length ? (
            <ToolList tools={recent} label={t("ui.recent")} />
          ) : (
            <ToolList
              tools={pick([
                "image.compress",
                "pdf.merge",
                "video.convert",
                "dev.json",
                "general.qr",
                "files.duplicates",
              ])}
              label={t("ui.start_with")}
            />
          )}
        </section>
        <section>
          <h2>{t("ui.i_want_to")}</h2>
          <ul className="intents">
            {INTENTS.filter((i) => tools.has(i.tool)).map((i) => (
              <li key={i.key}>
                <button type="button" className="menu-item" onClick={() => openTool(i.tool, { params: i.params })}>
                  <span className="grow">{t(`intent.${i.key}`)}</span>
                  <span className="faint">{toolName(i.tool)}</span>
                </button>
              </li>
            ))}
          </ul>
        </section>
      </div>
    </div>
  );
}
