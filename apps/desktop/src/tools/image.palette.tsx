import { useEffect, useState } from "react";
import { patchBench, toast, toastError, useBench, useToolState } from "@/app/store";
import { contrast, formats, parseColor, type RGB } from "@/lib/color";
import { percent } from "@/lib/format";
import { t } from "@/lib/i18n";
import { call, ipc, thumbUrl } from "@/lib/ipc";
import type { ToolSpec } from "@/lib/types";
import { Segmented } from "@/ui";
import { EmptyMat } from "@/workbench/FileBench";
import { entryOf, PathField } from "@/workbench/Pieces";
import { CodeOut, Slide, Split } from "@/workbench/Screen";
import type { PaletteResult } from "./api/image";

const k = (s: string) => t(`image.palette.s.${s}`);

export default function ImagePalette({ spec }: { spec: ToolSpec }) {
  const { files } = useBench(spec.id);
  const path = files[0]?.path;
  const [{ count, as }, set] = useToolState("image.palette", { count: 6, as: "HEX" });
  const [colors, setColors] = useState<PaletteResult>([]);
  useEffect(() => {
    if (!path) return;
    let live = true;
    const timer = setTimeout(
      () =>
        call<PaletteResult>("image.palette", { path, count })
          .then((c) => live && setColors(c))
          .catch(toastError),
      80,
    );
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [path, count]);
  if (!path) return <EmptyMat spec={spec} />;
  const say = (hex: string) => formats(parseColor(hex) ?? [0, 0, 0, 1])[as] ?? hex;
  return (
    <Split
      controls={
        <>
          <PathField
            label={t("ui.picture")}
            kinds={["image"]}
            value={path}
            onChange={(p) => patchBench(spec.id, { files: [entryOf(p, "image")] })}
          />
          <Slide label={k("count")} min={2} max={16} value={count} onChange={(v) => set({ count: Math.trunc(v) })} />
          <Segmented
            label={k("copy_as")}
            value={as}
            onChange={(v) => set({ as: v })}
            options={["HEX", "RGB", "HSL", "OKLCH"].map((v) => ({ value: v, label: v }))}
          />
          {colors.length > 0 && <CodeOut code={colors.map((c, i) => `--color-${i + 1}: ${say(c.hex)};`).join("\n")} />}
        </>
      }
    >
      <div className="mat palette-image">
        <img src={thumbUrl(path, 1200)} alt="" draggable={false} />
      </div>
      {/* Widths follow how much of the picture each color covers. */}
      <div className="shares">
        {colors.map((c) => {
          const p = parseColor(c.hex)!;
          const rgb: RGB = [p[0], p[1], p[2]];
          return (
            <button
              key={c.hex}
              type="button"
              style={{
                background: c.hex,
                flexGrow: c.share,
                color: contrast(rgb, [1, 1, 1]) > contrast(rgb, [0, 0, 0]) ? "#fff" : "#000",
              }}
              aria-label={`${t("ui.copy")} ${say(c.hex)}, ${percent(c.share)}`}
              data-tip={`${say(c.hex)}  ${percent(c.share)}`}
              onClick={() => ipc.copyText(say(c.hex)).then(() => toast(t("ui.copied_value", { value: say(c.hex) })))}
            >
              <span className="mono">{c.hex}</span>
              <span className="num">{percent(c.share)}</span>
            </button>
          );
        })}
      </div>
    </Split>
  );
}
