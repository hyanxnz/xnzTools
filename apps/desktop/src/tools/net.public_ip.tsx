import { useEffect, useState } from "react";
import { useToolState } from "@/app/store";
import { useTask } from "@/app/tasks";
import { t } from "@/lib/i18n";
import { call } from "@/lib/ipc";
import { Select } from "@/ui";
import { NetBar } from "@/workbench/NetBar";
import { Values } from "@/workbench/Screen";
import type { NetPublicIpResult, NetPublicIpServicesResult } from "./api/system";

const r = (s: string) => t(`net.public_ip.r.${s}`);

export default function PublicIp() {
  const [{ service, result }, set] = useToolState("net.public_ip", {
    service: "",
    result: null as NetPublicIpResult | null,
  });
  const [services, setServices] = useState<NetPublicIpServicesResult["services"]>([]);
  const task = useTask("net.public_ip");
  useEffect(
    () => void call<NetPublicIpServicesResult>("net.public_ip_services", {}).then((x) => setServices(x.services)),
    [],
  );
  const now = services.find((s) => s.id === service) ?? services[0];
  const run = async () => {
    set({ result: null });
    const x = await task.run<NetPublicIpResult>("net.public_ip", { service: now?.id });
    if (x) set({ result: x });
  };
  return (
    <div className="screen scroll">
      <NetBar label={t("net.public_ip.s.run")} run={run} running={task.running} cancel={task.cancel} disabled={!now}>
        <div style={{ width: 220 }}>
          <Select
            label={r("service")}
            value={now?.id ?? ""}
            options={services.map((s) => ({ value: s.id, label: s.operator }))}
            onChange={(v) => set({ service: v })}
          />
        </div>
      </NetBar>
      {now && (
        <p className="field-hint">{t("net.public_ip.s.asks", { host: [now.v4, now.v6].filter(Boolean).join(", ") })}</p>
      )}
      {result && (
        <Values
          big
          rows={[
            ...(result.v4 ? [{ label: r("v4"), value: result.v4 }] : []),
            ...(result.v6 ? [{ label: r("v6"), value: result.v6 }] : []),
          ]}
        />
      )}
      {result && !result.v4 && <p className="dim">{r("no_v4")}</p>}
      {result && !result.v6 && <p className="dim">{r("no_v6")}</p>}
    </div>
  );
}
