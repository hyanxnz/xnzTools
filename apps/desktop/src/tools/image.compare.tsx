import { useEffect, useState } from "react";
import { patchBench, toastError, useBench } from "@/app/store";
import { bytes, percent } from "@/lib/format";
import { getLang, t } from "@/lib/i18n";
import { call, ipc, thumbUrl } from "@/lib/ipc";
import type { FileEntry, ToolSpec } from "@/lib/types";
import { Segmented } from "@/ui";
import { MatPreview } from "@/workbench/Mat";
import { Blank, PathField } from "@/workbench/Pieces";
import { Slide, Split, Values } from "@/workbench/Screen";
import type { CompareResult } from "./api/image";

const k = (s: string) => t(`image.compare.s.${s}`);

export default function ImageCompare({ spec }: { spec: ToolSpec }) {
  const { files } = useBench(spec.id);
  const [a, b] = files;
  const [result, setResult] = useState<CompareResult | null>(null);
  const [busy, setBusy] = useState(false);
  const [view, setView] = useState("slide");
  const [tolerance, setTolerance] = useState(0);
  useEffect(() => {
    setResult(null);
    if (!a || !b) return;
    let live = true;
    setBusy(true);
    const timer = setTimeout(() => {
      call<CompareResult>("image.compare", { a: a.path, b: b.path, tolerance })
        .then((r) => live && setResult(r))
        .catch((e) => live && toastError(e))
        .finally(() => live && setBusy(false));
    }, 120);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [a, b, tolerance]);
  const put = async (i: number, path: string) => {
    try {
      const [entry] = await ipc.listFiles([path], ["image"]);
      if (!entry) return;
      const next: FileEntry[] = files.slice(0, 2);
      next[i === 1 && !next.length ? 0 : i] = entry;
      patchBench(spec.id, { files: next });
    } catch (e) {
      toastError(e);
    }
  };
  const side = (f: FileEntry | undefined, s?: { width: number; height: number }) =>
    f && s ? { url: thumbUrl(f.path, 2400), size: f.size, ...s } : null;
  const n = (v: number, digits: number) => v.toLocaleString(getLang(), { maximumFractionDigits: digits });
  return (
    <Split
      controls={
        <>
          <PathField label="A" kinds={["image"]} value={a?.path ?? ""} onChange={(p) => put(0, p)} />
          <PathField label="B" kinds={["image"]} value={b?.path ?? ""} onChange={(p) => put(1, p)} />
          {result?.diff_png_base64 && (
            <Segmented
              label={k("view")}
              value={view}
              onChange={setView}
              options={[
                { value: "slide", label: k("slide") },
                { value: "diff", label: k("diff") },
              ]}
            />
          )}
          <Slide
            label={k("tolerance")}
            min={0}
            max={64}
            value={tolerance}
            onChange={(v) => setTolerance(Math.trunc(v))}
          />
          {result && a && b && (
            <Values
              rows={[
                {
                  label: k("result"),
                  value: k(
                    result.identical ? "identical" : result.changed_ratio === undefined ? "other_shape" : "different",
                  ),
                },
                {
                  label: k("dimensions"),
                  value: result.same_size
                    ? `${result.a.width}×${result.a.height}`
                    : `${result.a.width}×${result.a.height} / ${result.b.width}×${result.b.height}`,
                },
                { label: k("file_size"), value: `${bytes(a.size)} / ${bytes(b.size)}` },
                ...(result.changed_ratio === undefined
                  ? []
                  : [{ label: k("changed"), value: percent(result.changed_ratio) }]),
                ...(result.ssim === undefined ? [] : [{ label: "SSIM", value: n(result.ssim, 4) }]),
                ...(typeof result.psnr === "number" ? [{ label: "PSNR", value: `${n(result.psnr, 1)} dB` }] : []),
              ]}
            />
          )}
          {result?.scaled && <p className="field-hint">{k("scaled")}</p>}
        </>
      }
    >
      {!a || !b ? (
        <Blank title={k("choose")}>{k("hint")}</Blank>
      ) : view === "diff" && result?.diff_png_base64 ? (
        <div className="mat palette-image grow">
          <img src={`data:image/png;base64,${result.diff_png_base64}`} alt={k("diff")} draggable={false} />
        </div>
      ) : (
        <div className="stage-fill">
          <MatPreview before={side(a, result?.a)} after={side(b, result?.b)} busy={busy} />
        </div>
      )}
    </Split>
  );
}
