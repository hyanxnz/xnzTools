import { FloppyDisk } from "@phosphor-icons/react";
import { toast, toastError, useToolState } from "@/app/store";
import { t } from "@/lib/i18n";
import { call, ipc } from "@/lib/ipc";
import { useCall } from "@/lib/useCall";
import { Button, CopyButton } from "@/ui";
import { TextPane } from "@/workbench/TextInput";
import type { TextMarkdownExportResult, TextMarkdownResult } from "./api/text";

const k = (s: string) => t(`dev.markdown.s.${s}`);

export default function Markdown() {
  const [{ text }, set] = useToolState("dev.markdown", { text: "" });
  const { data } = useCall<TextMarkdownResult>("text.markdown", { text }, 60);
  const save = async () => {
    const path = await ipc.pickSave(`${k("filename")}.html`);
    if (!path) return;
    try {
      await ipc.saveText(path, (await call<TextMarkdownExportResult>("text.markdown_export", { text })).html);
      toast(t("ui.saved"));
    } catch (e) {
      toastError(e);
    }
  };
  // Links open in the browser: following one here would replace the app.
  const click = (e: React.MouseEvent) => {
    const a = (e.target as Element).closest("a");
    if (!a) return;
    e.preventDefault();
    const href = a.getAttribute("href") ?? "";
    if (/^https?:/i.test(href)) void call("shell.open_url", { url: href }).catch(toastError);
    else if (href.startsWith("#")) document.getElementById(decodeURIComponent(href.slice(1)))?.scrollIntoView();
  };
  return (
    <div className="text-bench">
      <div className="panes">
        <TextPane title="Markdown" lang="markdown" value={text} onChange={(v) => set({ text: v })} autoFocus />
        <section className="pane">
          <header className="pane-head">
            <h3>{k("preview")}</h3>
            <span className="grow" />
            <CopyButton text={data?.html ?? ""}>{k("copy_html")}</CopyButton>
            <Button small icon={<FloppyDisk size={14} />} disabled={!text.trim()} onClick={save}>
              {k("save")}
            </Button>
          </header>
          {/* biome-ignore lint/a11y/useKeyWithClickEvents: Enter on a link fires click too */}
          <article
            className="prose scroll selectable"
            onClick={click}
            // biome-ignore lint/security/noDangerouslySetInnerHtml: the engine escapes raw HTML and drops script links; the CSP blocks the rest
            dangerouslySetInnerHTML={{ __html: data?.html ?? "" }}
          />
        </section>
      </div>
    </div>
  );
}
