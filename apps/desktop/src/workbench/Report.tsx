import { WarningCircle } from "@phosphor-icons/react";
import { bytes } from "@/lib/format";
import { getLang, t, tAny } from "@/lib/i18n";
import { CopyButton } from "@/ui";
import { dateTime } from "./Pieces";

interface ReportRow {
  label: string;
  value: unknown;
  format?: "bytes" | "number" | "datetime" | "bool" | "mono" | "code" | "text";
  warning?: boolean;
}
export interface ReportData {
  groups: { key: string; rows: ReportRow[] }[];
  warnings?: string[];
}

/** The engine writes measures with a point (`2.68 MB`); versions, times and names must stay as they are. */
const local = (s: string) => (/^-?\d+\.\d+( (kB|MB|GB|kbps|Mbps|kHz|Hz|fps|dB|dpi|mm|cm|in|s|EV))?$/.test(s) ? s.replace(".", (1.1).toLocaleString(getLang())[1]!) : s);
const text = (v: unknown): string => (typeof v === "string" ? local(v) : Array.isArray(v) ? v.map(text).join(", ") : String(v ?? ""));

const shown = (r: ReportRow, label: (k: string) => string): string => {
  const v = r.value;
  if (r.format === "code") return label(String(v));
  if (r.format === "bool" || typeof v === "boolean") return t(v ? "ui.yes" : "ui.no");
  if (typeof v !== "number") return text(v);
  if (r.format === "bytes") return v < 1000 ? bytes(v) : `${bytes(v)} (${v.toLocaleString(getLang())})`;
  if (r.format === "datetime") return dateTime(v, getLang());
  return v.toLocaleString(getLang(), { maximumFractionDigits: 6 });
};

/** Inspection results as grouped label/value rows. Clicking a value copies it. */
export function Report({ tool, data }: { tool: string; data: ReportData }) {
  const label = (k: string) => tAny([`${tool}.r.${k}`, `r.${k}`], k);
  return (
    <div className="report scroll">
      {data.warnings?.map((w) => (
        <p key={w} className="callout warn">
          <WarningCircle size={16} color="var(--warn)" />
          {tAny([`${tool}.r.warn_${w}`, `${tool}.r.${w}`], w)}
        </p>
      ))}
      {data.groups.filter((g) => g.rows.length).map((g, n) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: a video has one group per audio track, all with the same key
        <section key={n}>
          <h3>{label(g.key)}</h3>
          <dl>
            {g.rows.map((r, i) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: labels can repeat, order is fixed
              <div key={i} className="report-row">
                <dt className="dim">{label(r.label)}</dt>
                <dd className={`selectable ${r.format === "mono" ? "mono" : ""} ${r.warning ? "err-text" : ""}`}>{shown(r, label)}</dd>
                <CopyButton text={r.format === "mono" ? text(r.value) : shown(r, label)} />
              </div>
            ))}
          </dl>
        </section>
      ))}
    </div>
  );
}
