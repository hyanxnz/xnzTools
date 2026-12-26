import { WarningCircle } from "@phosphor-icons/react";
import { tAny } from "@/lib/i18n";
import { CopyButton } from "@/ui";

export interface ReportData {
  groups: { key: string; rows: { label: string; value: unknown }[] }[];
  warnings?: string[];
}

const text = (v: unknown): string => (typeof v === "string" ? v : Array.isArray(v) ? v.map(text).join(", ") : String(v ?? ""));

/** Inspection results as grouped label/value rows. Clicking a value copies it. */
export function Report({ tool, data }: { tool: string; data: ReportData }) {
  const label = (k: string) => tAny([`${tool}.r.${k}`, `r.${k}`], k);
  return (
    <div className="report scroll">
      {data.warnings?.map((w) => (
        <p key={w} className="callout warn">
          <WarningCircle size={16} color="var(--warn)" />
          {label(w)}
        </p>
      ))}
      {data.groups.filter((g) => g.rows.length).map((g) => (
        <section key={g.key}>
          <h3>{label(g.key)}</h3>
          <dl>
            {g.rows.map((r, i) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: labels can repeat, order is fixed
              <div key={i} className="report-row">
                <dt className="dim">{label(r.label)}</dt>
                <dd className="selectable">{text(r.value)}</dd>
                <CopyButton text={text(r.value)} />
              </div>
            ))}
          </dl>
        </section>
      ))}
    </div>
  );
}
