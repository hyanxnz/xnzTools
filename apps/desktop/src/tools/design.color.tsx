import { Eyedropper } from "@phosphor-icons/react";
import { useToolState } from "@/app/store";
import { contrast, formats, parseColor, type RGB, toHex } from "@/lib/color";
import { t } from "@/lib/i18n";
import { Button, Field } from "@/ui";
import { ColorField } from "@/workbench/ParamField";
import { Split, Values } from "@/workbench/Screen";

/** The browser's screen eyedropper, present in WebView2. */
export async function pickFromScreen(): Promise<string | null> {
  const Dropper = (window as unknown as { EyeDropper?: new () => { open(): Promise<{ sRGBHex: string }> } }).EyeDropper;
  if (!Dropper) return null;
  try {
    return (await new Dropper().open()).sRGBHex;
  } catch {
    return null;
  }
}

export default function Color() {
  const [{ value }, set] = useToolState("design.color", { value: "#ff7a1a" });
  const c = parseColor(value);
  const rgb: RGB = c ? [c[0], c[1], c[2]] : [0, 0, 0];
  const ink = contrast(rgb, [1, 1, 1]) > contrast(rgb, [0, 0, 0]) ? "#fff" : "#000";
  return (
    <Split
      controls={
        <>
          <Field
            label={t("design.color.s.any")}
            hint={t("design.color.s.any_hint")}
            error={value.trim() && !c ? t("design.color.s.unknown") : undefined}
          >
            {({ id, describedBy }) => (
              <input
                id={id}
                aria-describedby={describedBy}
                className="input mono"
                spellCheck={false}
                value={value}
                aria-invalid={!c}
                onChange={(e) => set({ value: e.target.value })}
              />
            )}
          </Field>
          <Field label={t("p.color")}>
            {({ id }) => <ColorField id={id} value={c ? toHex(c) : "#000000"} onChange={(v) => set({ value: v })} />}
          </Field>
          <Button
            icon={<Eyedropper size={15} />}
            onClick={async () => {
              const hex = await pickFromScreen();
              if (hex) set({ value: hex });
            }}
          >
            {t("design.color.s.screen")}
          </Button>
        </>
      }
    >
      {c && (
        <>
          <div className="swatch-big checker">
            <div className="mono" style={{ background: toHex(c), color: ink }}>
              {toHex(c)}
            </div>
          </div>
          <Values big rows={Object.entries(formats(c)).map(([label, v]) => ({ label, value: v }))} />
        </>
      )}
    </Split>
  );
}
