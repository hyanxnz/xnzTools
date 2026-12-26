import { useToolState } from "@/app/store";
import { tidy } from "@/lib/calc";
import { getLang, t } from "@/lib/i18n";
import { convert, UNITS } from "@/lib/units";
import { Select } from "@/ui";
import { Num, Values } from "@/workbench/Screen";

const START: Record<string, string> = {
  length: "m",
  mass: "kg",
  temperature: "c",
  area: "m2",
  volume: "l",
  speed: "kmh",
  time: "h",
  data: "gb",
  power: "w",
  fuel: "kml",
};

export default function Units() {
  const [{ dim, from, value }, set] = useToolState("general.units", { dim: "length", from: "m", value: 1 });
  const list = UNITS[dim]!;
  const unit = list.find((u) => u.id === from) ?? list[0]!;
  const show = (n: number) => {
    const v = tidy(n);
    const small = v !== 0 && (Math.abs(v) < 1e-6 || Math.abs(v) >= 1e15);
    return small ? v.toExponential(6) : v.toLocaleString(getLang(), { maximumSignificantDigits: 10 });
  };
  return (
    <div className="split">
      <ul className="split-controls scroll side-list" aria-label={t("general.units.s.kind")}>
        {Object.keys(UNITS).map((d) => (
          <li key={d}>
            <button
              type="button"
              aria-current={d === dim}
              className="menu-item"
              onClick={() =>
                set({
                  dim: d,
                  from: START[d] && UNITS[d]!.some((u) => u.id === START[d]) ? START[d] : UNITS[d]![0]!.id,
                })
              }
            >
              {t(`general.units.s.${d}`)}
            </button>
          </li>
        ))}
      </ul>
      <div className="split-main scroll">
        <div className="row big-row">
          <Num label={t("general.units.s.value")} value={value} width={180} onChange={(v) => set({ value: v })} />
          <div style={{ width: 130 }}>
            <Select
              label={t("general.units.s.unit")}
              value={unit.id}
              options={list.map((u) => ({ value: u.id, label: u.names[0]! }))}
              onChange={(v) => set({ from: v })}
            />
          </div>
        </div>
        <Values
          big
          rows={list
            .filter((u) => u.id !== unit.id)
            .map((u) => ({
              label: u.names[0]!,
              value: show(convert(value, unit, u)),
              copy: String(tidy(convert(value, unit, u))),
            }))}
        />
      </div>
    </div>
  );
}
