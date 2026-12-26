import { FloppyDisk } from "@phosphor-icons/react";
import { useEffect } from "react";
import { patchBench, toast, toastError, useBench, useToolState } from "@/app/store";
import { bytes } from "@/lib/format";
import { t } from "@/lib/i18n";
import { call, ipc } from "@/lib/ipc";
import type { ToolSpec } from "@/lib/types";
import { Button, CopyButton, Field, Segmented, Switch } from "@/ui";
import { reveal } from "@/workbench/FileTable";
import { Blank, baseName, entryOf, PathField } from "@/workbench/Pieces";
import { Split } from "@/workbench/Screen";
import type { FromBase64Result, ToBase64Result } from "./api/files";

const k = (s: string, a?: Record<string, string | number>) => t(`dev.base64_file.s.${s}`, a);

export default function Base64File({ spec }: { spec: ToolSpec }) {
  const { files } = useBench(spec.id);
  const path = files[0]?.path ?? "";
  const [{ mode, uri, input, out }, set] = useToolState("dev.base64_file", {
    mode: "to",
    uri: true,
    input: "",
    out: null as ToBase64Result | null,
  });
  // biome-ignore lint/correctness/useExhaustiveDependencies: converts whenever the file or the option changes
  useEffect(() => {
    if (!path) return;
    let live = true;
    set({ out: null });
    call<ToBase64Result>("files.to_base64", { path, data_uri: uri })
      .then((r) => live && set({ out: r }))
      .catch(toastError);
    return () => {
      live = false;
    };
  }, [path, uri]);
  const save = async () => {
    const type = /^\s*data:[\w.+-]+\/([\w-]+)/.exec(input)?.[1];
    const to = await ipc.pickSave(
      `${k("filename")}.${{ jpeg: "jpg", svg: "svg", plain: "txt", "octet-stream": "bin" }[type ?? ""] ?? type ?? "bin"}`,
    );
    if (!to) return;
    try {
      const r = await call<FromBase64Result>("files.from_base64", { text: input, path: to });
      toast(`${baseName(r.path)}, ${bytes(r.size)}`, {
        action: { label: t("ui.show_in_folder"), run: () => void reveal(r.path) },
      });
    } catch (e) {
      toastError(e);
    }
  };
  return (
    <Split
      controls={
        <>
          <Segmented
            label={k("direction")}
            value={mode}
            options={[
              { value: "to", label: k("to") },
              { value: "from", label: k("from") },
            ]}
            onChange={(v) => set({ mode: v })}
          />
          {mode === "to" ? (
            <>
              <PathField
                label={k("file")}
                value={path}
                onChange={(p) => patchBench(spec.id, { files: [entryOf(p)] })}
              />
              <Field label={k("data_uri")} hint={k("data_uri_hint")} inline>
                {({ id }) => <Switch checked={uri} labelledBy={`${id}-l`} onChange={(v) => set({ uri: v })} />}
              </Field>
            </>
          ) : (
            <Button variant="primary" icon={<FloppyDisk size={15} />} disabled={!input.trim()} onClick={save}>
              {k("save")}
            </Button>
          )}
        </>
      }
    >
      {mode === "from" ? (
        <textarea
          className="input mono big-text"
          spellCheck={false}
          aria-label="Base64"
          placeholder="data:image/png;base64,…"
          value={input}
          onChange={(e) => set({ input: e.target.value })}
        />
      ) : out ? (
        <>
          <div className="row" style={{ marginBottom: 8 }}>
            <span className="dim grow">
              {out.mime}, {bytes(out.size)} → {bytes(out.text.length)}
            </span>
            <CopyButton text={out.text}>{t("ui.copy")}</CopyButton>
          </div>
          {/* Showing megabytes of base64 helps nobody and freezes text layout. */}
          <pre className="mono selectable big-text out">
            {out.text.length > 20_000 ? `${out.text.slice(0, 20_000)}…` : out.text}
          </pre>
        </>
      ) : (
        <Blank title={k("choose")} />
      )}
    </Split>
  );
}
