import { CheckCircle, MinusCircle, WarningCircle, XCircle } from "@phosphor-icons/react";
import { useEffect } from "react";
import { useToolState } from "@/app/store";
import { useTask } from "@/app/tasks";
import { duration } from "@/lib/format";
import { t } from "@/lib/i18n";
import { NetBar } from "@/workbench/NetBar";
import type { DiagnoseStep, DiagnoseStepId, NetDiagnoseProgress, NetDiagnoseResult } from "./api/system";

const r = (s: string, a?: Record<string, string>) => t(`net.diagnose.r.${s}`, a);
const ORDER: DiagnoseStepId[] = ["adapter", "address", "gateway", "dns", "internet", "https", "clock"];
const ICON = {
  ok: <CheckCircle size={20} color="var(--ok)" />,
  warn: <WarningCircle size={20} color="var(--warn)" />,
  fail: <XCircle size={20} color="var(--err)" />,
  skipped: <MinusCircle size={20} color="var(--text-3)" />,
};

/** The connection drawn as the path a packet takes, so the broken link is the thing you see. */
export default function Diagnose() {
  const [{ steps, conclusion }, set] = useToolState("net.diagnose", { steps: [] as DiagnoseStep[], conclusion: "" });
  const task = useTask<NetDiagnoseProgress>("net.diagnose");
  const p = task.progress;
  // biome-ignore lint/correctness/useExhaustiveDependencies: one update per event
  useEffect(() => {
    if (p?.type === "step") set((s) => ({ steps: [...s.steps.filter((x) => x.id !== p.step.id), p.step] }));
  }, [p]);
  const run = async () => {
    set({ steps: [], conclusion: "" });
    const x = await task.run<NetDiagnoseResult>("net.diagnose", {});
    if (x) set({ steps: x.steps, conclusion: x.conclusion });
  };
  const next = ORDER.find((id) => !steps.some((s) => s.id === id));
  return (
    <div className="screen scroll">
      <NetBar
        label={t(steps.length ? "net.diagnose.s.again" : "net.diagnose.s.run")}
        run={run}
        running={task.running}
        cancel={task.cancel}
      >
        <p className={`grow ${conclusion ? "conclusion" : "dim"}`} role="status">
          {conclusion ? r(`conclusion_${conclusion}`) : t("net.diagnose.s.hosts")}
        </p>
      </NetBar>
      <ol className="hops">
        {ORDER.map((id) => {
          const s = steps.find((x) => x.id === id);
          return (
            <li key={id} data-status={s?.status}>
              {s ? (
                ICON[s.status]
              ) : task.running && id === next ? (
                <span className="spinner" />
              ) : (
                <span className="hop-dot" />
              )}
              <span className="stack grow" style={{ gap: 0 }}>
                <strong>{r(`step_${id}`)}</strong>
                {s && <span className="dim">{r(s.code, s.args)}</span>}
              </span>
              {s?.ms != null && <span className="num faint">{duration(s.ms)}</span>}
            </li>
          );
        })}
      </ol>
    </div>
  );
}
