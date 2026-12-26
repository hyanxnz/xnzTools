import { FloppyDisk } from "@phosphor-icons/react";
import type { ReactNode } from "react";
import { toast, toastError } from "@/app/store";
import { errorText, t } from "@/lib/i18n";
import { call, ipc } from "@/lib/ipc";
import type { AppError } from "@/lib/types";
import type { FromBase64Result } from "@/tools/api/files";
import type { TextCodeDrawing } from "@/tools/api/text";
import { Button, Callout, Field, Switch } from "@/ui";
import { reveal } from "@/workbench/FileTable";
import { ColorField } from "./ParamField";
import { Split } from "./Screen";

export interface Look {
  dark: string;
  light: string;
  clear: boolean;
}
export const LOOK: Look = { dark: "#000000", light: "#ffffff", clear: false };
export const lookArgs = (l: Look) => ({ dark: l.dark, light: l.clear ? "transparent" : l.light });

export function LookFields({ look, onChange }: { look: Look; onChange: (l: Partial<Look>) => void }) {
  return (
    <>
      <div className="pair">
        <Field label={t("p.color")}>
          {({ id }) => <ColorField id={id} value={look.dark} onChange={(dark) => onChange({ dark })} />}
        </Field>
        <Field label={t("p.background")}>
          {({ id }) => <ColorField id={id} value={look.light} onChange={(light) => onChange({ light })} />}
        </Field>
      </div>
      <Field label={t("general.qr.s.clear")} inline>
        {({ id }) => <Switch checked={look.clear} labelledBy={`${id}-l`} onChange={(clear) => onChange({ clear })} />}
      </Field>
    </>
  );
}

/** QR codes and barcodes share everything but their options: the drawing on the mat, warnings and saving. */
export function CodeScreen({
  tool,
  name,
  args,
  data,
  error,
  controls,
  caption,
}: {
  tool: string;
  name: string;
  args: Record<string, unknown>;
  data: TextCodeDrawing | null;
  error: AppError | null;
  controls: ReactNode;
  caption?: ReactNode;
}) {
  const save = async (format: "png" | "svg") => {
    const path = await ipc.pickSave(`${name}.${format}`);
    if (!path) return;
    try {
      let to = path;
      if (format === "svg") await ipc.saveText(path, data?.svg ?? "");
      else {
        const png = await call<TextCodeDrawing>(tool, { ...args, format: "png", size: 2048 });
        to = (await call<FromBase64Result>("files.from_base64", { text: png.png_base64, path })).path;
      }
      toast(t("ui.saved"), { action: { label: t("ui.show_in_folder"), run: () => void reveal(to) } });
    } catch (e) {
      toastError(e);
    }
  };
  return (
    <Split
      mat
      controls={
        <>
          {controls}
          {data?.warnings.map((w) => (
            <Callout key={w} tone="warn">
              {t(`general.qr.r.${w}`)}
            </Callout>
          ))}
          <div className="row">
            <Button variant="primary" icon={<FloppyDisk size={15} />} disabled={!data} onClick={() => save("png")}>
              {t("general.qr.s.save", { format: "PNG" })}
            </Button>
            <Button disabled={!data} onClick={() => save("svg")}>
              {t("general.qr.s.save", { format: "SVG" })}
            </Button>
          </div>
        </>
      }
    >
      <div className="code-stage">
        {error ? (
          <Callout tone="err" title={errorText(error)}>
            {error.detail}
          </Callout>
        ) : (
          data?.svg && (
            <>
              <img
                alt={t("general.qr.s.drawing")}
                src={`data:image/svg+xml;utf8,${encodeURIComponent(data.svg)}`}
                style={{ aspectRatio: `${data.width} / ${data.height}` }}
                draggable={false}
              />
              {caption}
            </>
          )
        )}
      </div>
    </Split>
  );
}
