import { ArrowClockwise } from "@phosphor-icons/react";
import { useCallback, useEffect, useState } from "react";
import { toastError } from "@/app/store";
import { getLang, t } from "@/lib/i18n";
import { call } from "@/lib/ipc";
import { Button, Switch } from "@/ui";
import { Values } from "@/workbench/Screen";
import type { NetAdapter, NetInterfacesResult } from "./api/system";

const r = (s: string) => t(`net.status.r.${s}`);
const speed = (bps: number) =>
  bps >= 1e9
    ? `${(bps / 1e9).toLocaleString(getLang(), { maximumFractionDigits: 1 })} Gb/s`
    : `${Math.round(bps / 1e6).toLocaleString(getLang())} Mb/s`;

function Adapter({ a }: { a: NetAdapter }) {
  const rows = [
    ...a.ipv4.map((x) => ({ key: x.address, label: `${r("ipv4")} (${r(`scope_${x.scope}`)})`, value: x.address })),
    ...a.ipv4
      .slice(0, 1)
      .flatMap((x) => (x.mask ? [{ label: r("mask"), value: `${x.mask} /${x.prefix}`, copy: x.mask }] : [])),
    ...a.ipv6.map((x) => ({ key: x.address, label: `${r("ipv6")} (${r(`scope_${x.scope}`)})`, value: x.address })),
    ...a.gateways.map((g) => ({ key: `g${g}`, label: r("gateways"), value: g })),
    ...(a.dns.length ? [{ label: r("dns"), value: a.dns.join(", ") }] : []),
    ...(a.mac ? [{ label: r("mac"), value: a.mac }] : []),
    { label: r("dhcp"), value: t(a.dhcp ? "ui.yes" : "ui.no") },
    ...(a.link_bps ? [{ label: r("link_bps"), value: speed(a.link_bps) }] : []),
    { label: r("mtu"), value: String(a.mtu) },
  ];
  return (
    <section>
      <h2>
        {a.name} <span className="dim plain">{r(`kind_${a.kind}`)}</span>{" "}
        {a.primary && <span className="tag">{r("primary")}</span>}
      </h2>
      <p className="faint">{a.description}</p>
      <Values rows={rows} />
    </section>
  );
}

export default function NetStatus() {
  const [adapters, setAdapters] = useState<NetAdapter[] | null>(null);
  const [all, setAll] = useState(false);
  const load = useCallback(
    () =>
      void call<NetInterfacesResult>("net.interfaces", {})
        .then((x) => setAdapters(x.adapters))
        .catch(toastError),
    [],
  );
  useEffect(load, [load]);
  const active = (a: NetAdapter) => a.primary || a.gateways.length > 0;
  const shown = adapters?.filter((a) => all || active(a)) ?? [];
  return (
    <div className="screen scroll">
      <div className="row">
        <Button small icon={<ArrowClockwise size={14} />} onClick={load}>
          {t("ui.refresh")}
        </Button>
        <label className="row dim">
          <Switch checked={all} label={t("net.status.s.all")} onChange={setAll} /> {t("net.status.s.all")}
        </label>
      </div>
      {adapters && !shown.length && <p className="dim">{t("net.status.s.none")}</p>}
      {shown.map((a) => (
        <Adapter key={a.id} a={a} />
      ))}
    </div>
  );
}
