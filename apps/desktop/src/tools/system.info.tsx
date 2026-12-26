import { ArrowClockwise } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { toastError } from "@/app/store";
import { bytes, duration, percent } from "@/lib/format";
import { getLang, t } from "@/lib/i18n";
import { call } from "@/lib/ipc";
import { Button, CopyButton } from "@/ui";
import type { SystemInfoResult } from "./api/system";

/** Memory is sold and shown by Windows in powers of two. */
const memory = (n: number) => `${(n / 1024 ** 3).toLocaleString(getLang(), { maximumFractionDigits: 1 })} GB`;
const r = (s: string) => t(`system.info.r.${s}`);
type Row = { label: string; value: string; used?: number; private?: boolean };

function groups(i: SystemInfoResult): { title: string; rows: Row[] }[] {
  const row = (label: string, value: string | number | null | undefined, extra: Partial<Row> = {}): Row[] =>
    value === null || value === undefined || value === "" ? [] : [{ label, value: String(value), ...extra }];
  return [
    {
      title: r("os"),
      rows: [
        ...row(r("os"), i.os.name),
        ...row(r("version"), i.os.version),
        ...row(r("build"), i.os.build),
        ...row(r("arch"), i.os.arch),
        ...row(r("uptime_s"), i.os.uptime_s === null ? null : duration(i.os.uptime_s * 1000)),
        ...row(r("hostname"), i.hostname, { private: true }),
      ],
    },
    {
      title: r("computer"),
      rows: [
        ...row(r("manufacturer"), i.computer.manufacturer),
        ...row(r("model"), i.computer.model),
        ...row(r("board"), i.computer.board),
        ...row(r("bios"), i.computer.bios),
      ],
    },
    {
      title: r("cpu"),
      rows: [
        ...row(r("model"), i.cpu.name),
        ...row(`${r("cores")} / ${r("threads")}`, `${i.cpu.cores ?? "?"} / ${i.cpu.threads}`),
        ...row(r("usage_percent"), percent(i.cpu.usage_percent / 100), { used: i.cpu.usage_percent / 100 }),
      ],
    },
    {
      title: r("memory"),
      rows: [
        ...row(r("total"), memory(i.memory.total)),
        ...row(r("used"), `${memory(i.memory.used)} (${percent(i.memory.used / i.memory.total)})`, {
          used: i.memory.used / i.memory.total,
        }),
      ],
    },
    { title: r("gpus"), rows: i.gpus.flatMap((g) => row(g.name, g.memory ? memory(g.memory) : "–")) },
    {
      title: r("disks"),
      rows: i.disks.flatMap((d) =>
        row(
          [d.mount, d.kind && r(d.kind), d.removable && r("removable")].filter(Boolean).join(" "),
          `${bytes(d.free)} ${r("free").toLowerCase()} / ${bytes(d.total)}`,
          { used: 1 - d.free / Math.max(1, d.total) },
        ),
      ),
    },
    {
      title: r("displays"),
      rows: i.displays.flatMap((d, n) =>
        row(
          d.primary ? r("primary") : String(n + 1),
          [`${d.width}×${d.height}`, d.hz && `${d.hz} Hz`, d.scale_percent && `${d.scale_percent}%`]
            .filter(Boolean)
            .join(", "),
        ),
      ),
    },
    {
      title: r("battery"),
      rows: i.battery
        ? row(
            r(i.battery.charging ? "charging" : i.battery.plugged ? "plugged" : "seconds_left"),
            [
              i.battery.percent !== null && percent(i.battery.percent / 100),
              i.battery.seconds_left !== null && duration(i.battery.seconds_left * 1000),
            ]
              .filter(Boolean)
              .join(", "),
          )
        : [],
    },
  ].filter((g) => g.rows.length);
}

export default function SystemInfo() {
  const [info, setInfo] = useState<SystemInfoResult | null>(null);
  const load = () => void call<SystemInfoResult>("system.info", {}).then(setInfo).catch(toastError);
  useEffect(load, []);
  if (!info) return <div className="blank dim">{t("ui.working")}</div>;
  const all = groups(info);
  const text = (safe: boolean) =>
    all
      .map(
        (g) =>
          `${g.title}\n${g.rows
            .filter((x) => !safe || !x.private)
            .map((x) => `  ${x.label}: ${x.value}`)
            .join("\n")}`,
      )
      .join("\n\n");
  return (
    <div className="screen scroll">
      <div className="row">
        <CopyButton text={() => text(true)}>{r("copy_anonymous")}</CopyButton>
        <CopyButton text={() => text(false)}>{t("system.info.s.copy_all")}</CopyButton>
        <Button small icon={<ArrowClockwise size={14} />} onClick={load}>
          {t("ui.refresh")}
        </Button>
      </div>
      <div className="sheet-cols" lang={getLang()}>
        {all.map((g) => (
          <section key={g.title}>
            <h2>{g.title}</h2>
            <dl>
              {g.rows.map((x, i) => (
                <div key={i} className="spec-row">
                  <dt className="dim">{x.label}</dt>
                  <dd className="selectable">{x.value}</dd>
                  {x.used !== undefined && (
                    <span className="meter" aria-hidden>
                      <i style={{ width: `${Math.min(100, x.used * 100)}%` }} />
                    </span>
                  )}
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>
    </div>
  );
}
