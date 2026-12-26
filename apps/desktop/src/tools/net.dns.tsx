import { useToolState } from "@/app/store";
import { useTask } from "@/app/tasks";
import { duration } from "@/lib/format";
import { errorText, t } from "@/lib/i18n";
import { CopyButton, Select } from "@/ui";
import { NetBar } from "@/workbench/NetBar";
import type { DnsAnswer, NetDnsProgress, NetDnsResult } from "./api/system";

const r = (s: string) => t(`net.dns.r.${s}`);
const TYPES = ["", "A", "AAAA", "CNAME", "MX", "TXT", "NS", "SOA", "SRV", "CAA", "PTR"];

const empty = (a: DnsAnswer) =>
  a.error
    ? errorText(a.error)
    : a.rcode === "NXDOMAIN"
      ? r("nxdomain")
      : a.rcode === "SERVFAIL"
        ? r("servfail")
        : a.rcode === "REFUSED"
          ? r("refused")
          : r("no_records");

export default function Dns() {
  const [{ name, type, server, custom, answers }, set] = useToolState("net.dns", {
    name: "",
    type: "",
    server: "system",
    custom: "",
    answers: [] as DnsAnswer[],
  });
  const task = useTask<NetDnsProgress>("net.dns");
  const run = async () => {
    set({ answers: [] });
    const x = await task.run<NetDnsResult>("net.dns", {
      name: name.trim(),
      types: type ? [type] : [],
      server: server === "custom" ? custom.trim() : server,
    });
    if (x) set({ answers: x.answers });
  };
  const missing = answers.some((a) => a.rcode === "NXDOMAIN");
  // Asking for every usual type leaves several empty; only a single chosen type needs to say so.
  const shown = missing
    ? answers.slice(0, 1)
    : answers.filter((a) => a.records.length || a.error || answers.length === 1);
  return (
    <div className="screen scroll">
      <NetBar
        label={t("net.dns.s.run")}
        run={run}
        running={task.running}
        cancel={task.cancel}
        disabled={!name.trim() || (server === "custom" && !custom.trim())}
      >
        <input
          autoFocus
          className="input grow"
          spellCheck={false}
          value={name}
          placeholder="example.com"
          aria-label={r("name")}
          onChange={(e) => set({ name: e.target.value })}
        />
        <div style={{ width: 110 }}>
          <Select
            label={r("type")}
            value={type}
            options={TYPES.map((v) => ({ value: v, label: v || t("net.dns.s.usual") }))}
            onChange={(v) => set({ type: v })}
          />
        </div>
        <div style={{ width: 180 }}>
          <Select
            label={r("server")}
            value={server}
            options={[
              { value: "system", label: r("server_system") },
              { value: "cloudflare", label: "Cloudflare 1.1.1.1" },
              { value: "google", label: "Google 8.8.8.8" },
              { value: "quad9", label: "Quad9 9.9.9.9" },
              { value: "custom", label: r("server_custom") },
            ]}
            onChange={(v) => set({ server: v })}
          />
        </div>
        {server === "custom" && (
          <input
            className="input mono"
            style={{ width: 150 }}
            spellCheck={false}
            placeholder="192.168.0.1:53"
            aria-label={r("server_custom")}
            value={custom}
            onChange={(e) => set({ custom: e.target.value })}
          />
        )}
      </NetBar>
      {shown.map((a) => (
        <section key={a.type}>
          <h3>
            {a.type} {a.ms !== null && <span className="faint num">{duration(a.ms)}</span>}{" "}
            {a.authoritative && <span className="tag">{r("authoritative")}</span>}
          </h3>
          {a.records.length ? (
            <ul>
              {a.records.map((x, i) => (
                <li key={i} className="record">
                  {x.type !== a.type && <span className="faint">{x.type}</span>}
                  {x.priority !== undefined && <span className="num dim">{x.priority}</span>}
                  <span className="mono selectable grow">{x.value}</span>
                  <span className="faint num" data-tip={r("ttl")}>
                    {duration(x.ttl * 1000)}
                  </span>
                  <CopyButton text={x.value} />
                </li>
              ))}
            </ul>
          ) : (
            <p className={a.error ? "err-text" : "dim"}>{empty(a)}</p>
          )}
        </section>
      ))}
    </div>
  );
}
