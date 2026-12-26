import { FloppyDisk } from "@phosphor-icons/react";
import { useEffect, useMemo, useState } from "react";
import { patchBench, toast, toastError, useBench, useToolState } from "@/app/store";
import { errorText, optionLabel, t } from "@/lib/i18n";
import { call, ipc, thumbUrl } from "@/lib/ipc";
import type { ToolSpec } from "@/lib/types";
import { useCall } from "@/lib/useCall";
import { Button, Callout, CopyButton, Field, Select, Switch } from "@/ui";
import { EmptyMat, FileBench, useProbe } from "@/workbench/FileBench";
import { baseName, entryOf, PathField } from "@/workbench/Pieces";
import { Split } from "@/workbench/Screen";
import type { OcrLanguagesResult } from "./api/system";

const k = (s: string, a?: Record<string, string | number>) => t(`image.ocr.s.${s}`, a);

interface Word {
  text: string;
  x: number;
  y: number;
  w: number;
  h: number;
}
interface Page {
  language: string;
  angle: number | null;
  lines: { text: string; words: Word[] }[];
}

/** Lines that follow each other closely belong to the same paragraph. */
export function paragraphs(lines: Page["lines"]): string {
  let out = "";
  let last: { bottom: number; h: number } | null = null;
  for (const l of lines) {
    if (!l.words.length) continue;
    const top = Math.min(...l.words.map((w) => w.y));
    const bottom = Math.max(...l.words.map((w) => w.y + w.h));
    if (last)
      out +=
        top - last.bottom > last.h * 0.9 || top < last.bottom - last.h * 2
          ? "\n\n"
          : l.text.startsWith("•") || l.text.startsWith("- ")
            ? "\n"
            : out.endsWith("-")
              ? ""
              : " ";
    if (out.endsWith("-") && /^\p{Ll}/u.test(l.text)) out = out.slice(0, -1);
    out += l.text;
    last = { bottom, h: bottom - top };
  }
  return out;
}

export default function ImageOcr({ spec }: { spec: ToolSpec }) {
  const { files } = useBench(spec.id);
  const [{ language, join }, set] = useToolState("image.ocr", { language: "auto", join: false });
  const [installed, setInstalled] = useState<OcrLanguagesResult["languages"]>([]);
  useEffect(() => {
    call<OcrLanguagesResult>("ocr.languages", {})
      .then((r) => setInstalled(r.languages))
      .catch(toastError);
  }, []);
  const file = files[0];
  const path = files.length === 1 ? file?.path : undefined;
  const probe = useProbe(path ? file : undefined);
  const { data, error } = useCall<Page>("ocr.image", path ? { path, language } : null, 0);
  const found = useMemo(
    () => (data ? (join ? paragraphs(data.lines) : data.lines.map((l) => l.text).join("\n")) : ""),
    [data, join],
  );
  const [text, setText] = useState("");
  useEffect(() => setText(found), [found]);

  if (!files.length)
    return (
      <EmptyMat
        spec={spec}
        extra={
          <p className="faint" style={{ marginTop: 12 }}>
            {t("general.scan.s.hint")}
          </p>
        }
      />
    );
  // Many pictures become many text files: that is ordinary batch work.
  if (files.length > 1) return <FileBench spec={spec} />;

  const save = async () => {
    const to = await ipc.pickSave(`${baseName(path!).replace(/\.[^.]+$/, "")}.txt`);
    if (!to) return;
    try {
      await ipc.saveText(to, text);
      toast(t("ui.saved"));
    } catch (e) {
      toastError(e);
    }
  };
  return (
    <Split
      mat
      controls={
        <>
          <PathField
            label={t("ui.picture")}
            kinds={["image"]}
            value={path!}
            onChange={(p) => patchBench(spec.id, { files: [entryOf(p, "image")] })}
          />
          <Field label={t("image.ocr.p.language")} hint={k("languages_hint")}>
            {({ id }) => (
              <Select
                id={id}
                value={language}
                options={[
                  { value: "auto", label: t("o.auto") },
                  ...installed.map((l) => ({
                    value: l.tag,
                    label:
                      optionLabel(spec.id, "language", l.tag) === l.tag
                        ? l.name
                        : optionLabel(spec.id, "language", l.tag),
                  })),
                ]}
                onChange={(v) => set({ language: v })}
              />
            )}
          </Field>
          <Field label={k("join")} inline>
            {({ id }) => <Switch checked={join} labelledBy={`${id}-l`} onChange={(v) => set({ join: v })} />}
          </Field>
          {error ? (
            <Callout tone="err" title={errorText(error)}>
              {error.detail}
            </Callout>
          ) : data && !data.lines.length ? (
            <Callout tone="warn" title={k("none")}>
              {k("none_hint")}
            </Callout>
          ) : (
            <>
              <textarea
                className="input ocr-text"
                aria-label={k("text")}
                aria-busy={!data}
                value={text}
                onChange={(e) => setText(e.target.value)}
              />
              <div className="row">
                <CopyButton text={text}>{t("ui.copy")}</CopyButton>
                <Button small icon={<FloppyDisk size={14} />} disabled={!text} onClick={save}>
                  {t("ui.save_as")}
                </Button>
              </div>
            </>
          )}
        </>
      }
    >
      <div className="code-stage">
        {probe?.width && probe.height ? (
          <div className="scan-image" style={{ aspectRatio: `${probe.width} / ${probe.height}` }}>
            <img src={thumbUrl(path!, 1600)} alt="" draggable={false} />
            <svg viewBox={`0 0 ${probe.width} ${probe.height}`} aria-hidden>
              <g
                className="words"
                transform={data?.angle ? `rotate(${data.angle} ${probe.width / 2} ${probe.height / 2})` : undefined}
              >
                {data?.lines.flatMap((l, i) =>
                  l.words.map((w, j) => (
                    <rect key={`${i}-${j}`} x={w.x} y={w.y} width={w.w} height={w.h}>
                      <title>{w.text}</title>
                    </rect>
                  )),
                )}
              </g>
            </svg>
            {!data && !error && <span className="spinner ocr-busy" role="status" aria-label={t("ui.working")} />}
          </div>
        ) : null}
      </div>
    </Split>
  );
}
