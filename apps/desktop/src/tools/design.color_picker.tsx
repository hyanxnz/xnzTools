import { Eyedropper, Trash } from "@phosphor-icons/react";
import { useEffect, useRef } from "react";
import { openTool, toast, useApp, useToolState } from "@/app/store";
import { formats, parseColor } from "@/lib/color";
import { t } from "@/lib/i18n";
import { ipc } from "@/lib/ipc";
import { Button, IconButton, Segmented } from "@/ui";
import { pickFromScreen } from "./design.color";

const k = (s: string) => t(`design.color_picker.s.${s}`);

export default function ColorPicker() {
  const [{ picked, as }, set] = useToolState("design.color_picker", { picked: [] as string[], as: "HEX" });
  const say = (hex: string) => formats(parseColor(hex)!)[as] ?? hex;
  const copy = (hex: string) => ipc.copyText(say(hex)).then(() => toast(t("ui.copied_value", { value: say(hex) })));
  const pick = async () => {
    const hex = await pickFromScreen();
    if (!hex) return;
    set((s) => ({ picked: [hex, ...s.picked.filter((c) => c !== hex)].slice(0, 60) }));
    await copy(hex);
  };
  const latest = useRef(pick);
  latest.current = pick;
  useEffect(() => {
    const go = () => void latest.current();
    addEventListener("xnz:run", go);
    return () => removeEventListener("xnz:run", go);
  }, []);
  return (
    <div className="screen scroll">
      <div className="row">
        <Button variant="primary" className="run" icon={<Eyedropper size={16} />} onClick={pick}>
          {k("pick")}
        </Button>
        <span className="dim grow">{k("hint")}</span>
        <div style={{ width: 260 }}>
          <Segmented
            label={k("copy_as")}
            value={as}
            onChange={(v) => set({ as: v })}
            options={["HEX", "RGB", "HSL", "OKLCH"].map((v) => ({ value: v, label: v }))}
          />
        </div>
      </div>
      {picked.length > 0 && (
        <ul className="picked">
          {picked.map((c) => (
            <li key={c}>
              <button type="button" className="menu-item" onClick={() => copy(c)}>
                <span className="answer-color" style={{ background: c }} />
                <span className="mono grow">{say(c)}</span>
              </button>
              <Button
                small
                variant="ghost"
                onClick={() => {
                  useApp.setState((s) => ({ tool: { ...s.tool, "design.color": { value: c } } }));
                  void openTool("design.color");
                }}
              >
                {k("details")}
              </Button>
              <IconButton
                small
                label={t("ui.remove_from_list")}
                icon={<Trash size={14} />}
                onClick={() => set({ picked: picked.filter((x) => x !== c) })}
              />
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
