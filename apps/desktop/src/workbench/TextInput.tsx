import { FolderOpen } from "@phosphor-icons/react";
import { lazy, type ReactNode, Suspense } from "react";
import { toastError } from "@/app/store";
import { t } from "@/lib/i18n";
import { ipc } from "@/lib/ipc";
import type { Diagnostic } from "@/lib/types";
import { Button } from "@/ui";

const Editor = lazy(() => import("@/ui/Editor"));

/** An editor with a heading and a way to load a file. */
export function TextPane({
  title,
  value,
  onChange,
  lang,
  marks,
  diagnostics,
  extra,
  autoFocus,
  placeholder,
}: {
  title: string;
  value: string;
  onChange?: (v: string) => void;
  lang?: string;
  marks?: { from: number; to: number; class: string }[];
  diagnostics?: Diagnostic[];
  extra?: ReactNode;
  autoFocus?: boolean;
  placeholder?: string;
}) {
  const load = async () => {
    try {
      const [path] = await ipc.pickFiles(["text"], false);
      if (path) onChange?.(await ipc.readText(path));
    } catch (e) {
      toastError(e);
    }
  };
  return (
    <section className="pane">
      <header className="pane-head">
        <h3>{title}</h3>
        <span className="grow" />
        {extra}
        {onChange && (
          <Button small variant="ghost" icon={<FolderOpen size={14} />} onClick={load}>
            {t("ui.open_file")}
          </Button>
        )}
      </header>
      <Suspense>
        <Editor
          value={value}
          onChange={onChange}
          lang={lang}
          label={title}
          placeholder={placeholder ?? (onChange ? t("ui.type_or_paste") : undefined)}
          diagnostics={diagnostics}
          marks={marks}
          autoFocus={autoFocus}
        />
      </Suspense>
    </section>
  );
}
