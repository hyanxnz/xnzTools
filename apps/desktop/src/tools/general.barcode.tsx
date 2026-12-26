import { useToolState } from "@/app/store";
import { t } from "@/lib/i18n";
import { useCall } from "@/lib/useCall";
import { Field, Select, Switch } from "@/ui";
import { CodeScreen, LOOK, type Look, LookFields, lookArgs } from "@/workbench/CodeScreen";
import { Slide } from "@/workbench/Screen";
import type { TextBarcodeArgs, TextBarcodeResult } from "./api/text";

const k = (s: string) => t(`general.barcode.s.${s}`);
/** Something valid to start from, so the format explains itself. */
const EXAMPLE: Record<TextBarcodeArgs["symbology"], string> = {
  ean13: "789100031550",
  ean8: "9638507",
  upca: "03600029145",
  code128: "XNZ-2026-001",
  code39: "XNZ 2026",
  itf: "1234567890",
  codabar: "A12345B",
  datamatrix: "XNZ-2026-001",
  pdf417: "xnzTools",
  aztec: "xnzTools",
};
const FLAT = ["datamatrix", "pdf417", "aztec"];

export default function Barcode() {
  const [s, set] = useToolState("general.barcode", {
    symbology: "ean13" as TextBarcodeArgs["symbology"],
    text: EXAMPLE.ean13,
    height: 50,
    label: true,
    look: LOOK as Look,
  });
  const linear = !FLAT.includes(s.symbology);
  const args = {
    text: s.text,
    symbology: s.symbology,
    ...(linear ? { bar_height: s.height, show_text: s.label } : {}),
    ...lookArgs(s.look),
  };
  const { data, error } = useCall<TextBarcodeResult>("text.barcode", s.text.trim() ? args : null, 80);
  return (
    <CodeScreen
      tool="text.barcode"
      name={s.symbology}
      args={args}
      data={data}
      error={error}
      caption={data && data.text !== s.text && !(linear && s.label) && <span className="mono dim">{data.text}</span>}
      controls={
        <>
          <Field label={k("kind")}>
            {({ id }) => (
              <Select
                id={id}
                value={s.symbology}
                options={(Object.keys(EXAMPLE) as (keyof typeof EXAMPLE)[]).map((v) => ({
                  value: v,
                  label: t(`general.barcode.r.${v}`),
                }))}
                onChange={(v) => set({ symbology: v, text: s.text === EXAMPLE[s.symbology] ? EXAMPLE[v] : s.text })}
              />
            )}
          </Field>
          <Field
            label={k("content")}
            hint={["ean13", "ean8", "upca"].includes(s.symbology) ? k("check_hint") : undefined}
          >
            {({ id }) => (
              <input
                id={id}
                className="input mono"
                spellCheck={false}
                value={s.text}
                onChange={(e) => set({ text: e.target.value })}
              />
            )}
          </Field>
          {linear && (
            <Slide label={k("height")} min={10} max={150} value={s.height} onChange={(height) => set({ height })} />
          )}
          {linear && (
            <Field label={k("label")} inline>
              {({ id }) => <Switch checked={s.label} labelledBy={`${id}-l`} onChange={(label) => set({ label })} />}
            </Field>
          )}
          <LookFields look={s.look} onChange={(l) => set({ look: { ...s.look, ...l } })} />
        </>
      }
    />
  );
}
