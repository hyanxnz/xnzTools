import { useEffect } from "react";
import { useToolState } from "@/app/store";
import { useTask } from "@/app/tasks";
import { getLang, t } from "@/lib/i18n";
import { NetBar } from "@/workbench/NetBar";
import { Num } from "@/workbench/Screen";
import type { NetPingProgress, NetPingResult, PingReply, PingSummary } from "./api/system";

const r = (s: string) => t(`net.ping.r.${s}`);

export default function Ping() {
  const [{ host, count, replies, summary, address }, set] = useToolState("net.ping", {
    host: "",
    count: 10,
    replies: [] as PingReply[],
    summary: null as PingSummary | null,
    address: "",
  });
  const task = useTask<NetPingProgress>("net.ping");
  const p = task.progress;
  // Each reply arrives as progress; keeping them here lets the chart grow while it runs.
  // biome-ignore lint/correctness/useExhaustiveDependencies: one update per event
  useEffect(() => {
    if (p?.type === "resolved") set({ address: p.address });
    if (p?.type === "reply") set((s) => ({ replies: [...s.replies.slice(0, p.seq - 1), p.reply], summary: p.summary }));
  }, [p]);
  const run = async () => {
    set({ replies: [], summary: null, address: "" });
    const x = await task.run<NetPingResult>("net.ping", { host: host.trim(), count });
    if (x) set({ replies: x.replies, summary: x.summary, address: x.address });
  };
  const ms = (v: number | null) =>
    v === null ? "–" : `${v.toLocaleString(getLang(), { maximumFractionDigits: 1 })} ms`;
  const top = Math.max(1, ...replies.map((x) => x.ms ?? 0));
  return (
    <div className="screen scroll">
      <NetBar label={t("net.ping.s.run")} run={run} running={task.running} cancel={task.cancel} disabled={!host.trim()}>
        <input
          autoFocus
          className="input grow"
          spellCheck={false}
          value={host}
          placeholder="1.1.1.1"
          aria-label={r("host")}
          onChange={(e) => set({ host: e.target.value })}
        />
        <span className="dim">{r("count")}</span>
        <Num
          label={r("count")}
          width={60}
          min={1}
          max={100}
          value={count}
          onChange={(v) => set({ count: Math.trunc(v) })}
        />
      </NetBar>
      {replies.length > 0 && (
        <>
          <div className="ping-chart" role="img" aria-label={`${r("avg_ms")} ${ms(summary?.avg_ms ?? null)}`}>
            {replies.map((x, i) => (
              <i
                key={i}
                data-lost={x.ms === null || undefined}
                style={{ height: x.ms === null ? "100%" : `${Math.max(4, (x.ms / top) * 100)}%` }}
                data-tip={`${i + 1}: ${x.ms === null ? r(`status_${x.status}`) : ms(x.ms)}`}
              />
            ))}
          </div>
          {address && <p className="mono dim selectable">{address}</p>}
        </>
      )}
      {summary && (
        <dl className="stats">
          {(["avg_ms", "min_ms", "max_ms", "jitter_ms"] as const).map((key) => (
            <div key={key}>
              <dt>{r(key)}</dt>
              <dd className="mono">{ms(summary[key])}</dd>
            </div>
          ))}
          <div data-bad={summary.loss_percent > 0 || undefined}>
            <dt>{r("loss_percent")}</dt>
            <dd className="mono">
              {summary.loss_percent.toLocaleString(getLang(), { maximumFractionDigits: 1 })}%{" "}
              <span className="faint">{`${summary.received}/${summary.sent}`}</span>
            </dd>
          </div>
        </dl>
      )}
    </div>
  );
}
