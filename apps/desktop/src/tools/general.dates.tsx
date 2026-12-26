import { ArrowsLeftRight } from "@phosphor-icons/react";
import { useToolState } from "@/app/store";
import {
  addDays,
  addMonths,
  addWorkdays,
  daysBetween,
  isoDay,
  parseDay,
  parts,
  today,
  workdaysBetween,
} from "@/lib/dates";
import { getLang, t } from "@/lib/i18n";
import { Field, IconButton, Select } from "@/ui";
import { Num, Values } from "@/workbench/Screen";

const k = (s: string, a?: Record<string, number>) => t(`general.dates.s.${s}`, a);

export default function Dates() {
  const [s, set] = useToolState("general.dates", {
    from: today(),
    to: isoDay(addDays(parseDay(today())!, 30)),
    base: today(),
    n: 30,
    unit: "days",
  });
  const from = parseDay(s.from);
  const to = parseDay(s.to);
  const base = parseDay(s.base);
  const num = (n: number) => n.toLocaleString(getLang());
  const long = (d: Date) =>
    d.toLocaleDateString(getLang(), {
      timeZone: "UTC",
      weekday: "long",
      day: "numeric",
      month: "long",
      year: "numeric",
    });
  const n = Math.trunc(s.n);
  const result =
    base &&
    (s.unit === "days"
      ? addDays(base, n)
      : s.unit === "weeks"
        ? addDays(base, n * 7)
        : s.unit === "months"
          ? addMonths(base, n)
          : s.unit === "years"
            ? addMonths(base, n * 12)
            : addWorkdays(base, n));
  const p = from && to && parts(from, to);
  const date = (key: "from" | "to" | "base", label: string) => (
    <Field label={label}>
      {({ id }) => (
        <input
          id={id}
          type="date"
          className="input mono"
          style={{ width: 160 }}
          max="9999-12-31"
          value={s[key]}
          onChange={(e) => set({ [key]: e.target.value })}
        />
      )}
    </Field>
  );
  return (
    <div className="screen scroll">
      <section>
        <h2>{k("between")}</h2>
        <div className="row" style={{ alignItems: "flex-end" }}>
          {date("from", k("from"))}
          <IconButton
            label={k("swap")}
            icon={<ArrowsLeftRight size={15} />}
            onClick={() => set({ from: s.to, to: s.from })}
          />
          {date("to", k("to"))}
        </div>
        {from && to && p && (
          <Values
            rows={[
              { label: k("days"), value: num(daysBetween(from, to)) },
              {
                label: k("full"),
                value: [
                  p.years && k("n_years", { n: p.years }),
                  p.months && k("n_months", { n: p.months }),
                  (p.days || (!p.years && !p.months)) && k("n_days", { n: p.days }),
                ]
                  .filter(Boolean)
                  .join(", "),
              },
              {
                label: k("weeks"),
                value: `${num(Math.trunc(daysBetween(from, to) / 7))} + ${Math.abs(daysBetween(from, to) % 7)}`,
              },
              { label: k("workdays"), value: num(workdaysBetween(from, to)) },
            ]}
          />
        )}
      </section>
      <section>
        <h2>{k("add")}</h2>
        <div className="row" style={{ alignItems: "flex-end" }}>
          {date("base", k("from"))}
          <Field label={k("amount")}>
            {({ id }) => <Num id={id} value={s.n} min={-100000} max={100000} onChange={(v) => set({ n: v })} />}
          </Field>
          <div style={{ width: 150 }}>
            <Select
              label={k("unit")}
              value={s.unit}
              onChange={(unit) => set({ unit })}
              options={["days", "weeks", "months", "years", "workdays"].map((v) => ({ value: v, label: k(v) }))}
            />
          </div>
        </div>
        {result && !Number.isNaN(result.getTime()) && (
          <Values rows={[{ label: k("result"), value: long(result), copy: isoDay(result) }]} />
        )}
      </section>
      <p className="field-hint">{k("holidays")}</p>
    </div>
  );
}
