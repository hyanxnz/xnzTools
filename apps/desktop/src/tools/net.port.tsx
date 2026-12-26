import { useEffect } from "react";
import { useToolState } from "@/app/store";
import { useTask } from "@/app/tasks";
import { duration } from "@/lib/format";
import { t } from "@/lib/i18n";
import { Button, Progress } from "@/ui";
import { NetBar } from "@/workbench/NetBar";
import type { NetPortProgress, NetPortResult, PortResult } from "./api/system";

const r = (s: string) => t(`net.port.r.${s}`);
const STATES = ["open", "filtered", "closed"] as const;

export default function Ports() {
  const [{ host, ports, results, address, only }, set] = useToolState("net.port", {
    host: "",
    ports: "80, 443",
    results: [] as PortResult[],
    address: "",
    only: "",
  });
  const task = useTask<NetPortProgress>("net.port");
  const p = task.progress;
  // biome-ignore lint/correctness/useExhaustiveDependencies: one update per event
  useEffect(() => {
    if (p?.type === "port") set((s) => ({ results: [...s.results, p.result] }));
  }, [p]);
  const run = async () => {
    set({ results: [], address: "", only: "" });
    const x = await task.run<NetPortResult>("net.port", { host: host.trim(), ports });
    if (x) set({ results: x.ports, address: x.address });
  };
  const count = (s: string) => results.filter((x) => x.state === s).length;
  const shown = [...results]
    .filter((x) => !only || x.state === only)
    .sort((a, b) => STATES.indexOf(a.state) - STATES.indexOf(b.state) || a.port - b.port);
  return (
    <div className="screen scroll">
      <NetBar
        label={t("net.port.s.run")}
        run={run}
        running={task.running}
        cancel={task.cancel}
        disabled={!host.trim() || !ports.trim()}
      >
        <input
          autoFocus
          className="input grow"
          spellCheck={false}
          value={host}
          placeholder="192.168.0.10"
          aria-label={r("host")}
          onChange={(e) => set({ host: e.target.value })}
        />
        <input
          className="input mono grow"
          spellCheck={false}
          value={ports}
          aria-label={r("ports")}
          onChange={(e) => set({ ports: e.target.value })}
        />
      </NetBar>
      <p className="field-hint">
        {r("ports_hint")} {t("net.port.s.yours")}
      </p>
      {task.running && p?.type === "port" && <Progress value={p.done / Math.max(1, p.total)} label={r("ports")} />}
      {results.length > 0 && (
        <section>
          <div className="row">
            {address && <span className="mono dim grow selectable">{address}</span>}
            {STATES.filter((s) => count(s)).map((s) => (
              <Button key={s} small aria-pressed={only === s} onClick={() => set({ only: only === s ? "" : s })}>
                {t(`net.port.s.${s}`)} <span className="num faint">{count(s)}</span>
              </Button>
            ))}
          </div>
          <ul style={{ marginTop: 10 }}>
            {shown.slice(0, 1024).map((x) => (
              <li key={x.port} className="record" data-state={x.state}>
                <span className="mono" style={{ width: 54 }}>
                  {x.port}
                </span>
                <span className={x.state === "open" ? "ok-text" : "dim"} style={{ width: 240 }}>
                  {r(x.state)}
                </span>
                <span className="faint grow" data-tip={r("service")}>
                  {x.service}
                </span>
                {x.ms !== null && <span className="num faint">{duration(x.ms)}</span>}
              </li>
            ))}
          </ul>
        </section>
      )}
    </div>
  );
}
