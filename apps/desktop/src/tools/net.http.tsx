import { Check, X } from "@phosphor-icons/react";
import { useToolState } from "@/app/store";
import { useTask } from "@/app/tasks";
import { bytes, duration } from "@/lib/format";
import { getLang, t } from "@/lib/i18n";
import { Callout, Select } from "@/ui";
import { NetBar } from "@/workbench/NetBar";
import { Values } from "@/workbench/Screen";
import type { NetHttpResult } from "./api/system";

const r = (s: string) => t(`net.http.r.${s}`);
const STAGES = ["dns_ms", "connect_ms", "tls_ms", "first_byte_ms", "download_ms"] as const;

export default function Http() {
  const [{ url, method, result }, set] = useToolState("net.http", {
    url: "",
    method: "GET",
    result: null as NetHttpResult | null,
  });
  const task = useTask("net.http");
  const run = async () => {
    set({ result: null });
    const to = /^[a-z]+:\/\//i.test(url.trim()) ? url.trim() : `https://${url.trim()}`;
    const x = await task.run<NetHttpResult>("net.http", { url: to, method });
    if (x) set({ result: x, url: to });
  };
  const res = result?.response;
  const cert = result?.tls?.certificate;
  const day = (s: number) => new Date(s * 1000).toLocaleDateString(getLang(), { dateStyle: "long" });
  let start = 0;
  return (
    <div className="screen scroll">
      <NetBar label={t("net.http.s.run")} run={run} running={task.running} cancel={task.cancel} disabled={!url.trim()}>
        <div style={{ width: 90 }}>
          <Select
            label={r("method")}
            value={method}
            options={["GET", "HEAD"].map((v) => ({ value: v, label: v }))}
            onChange={(v) => set({ method: v })}
          />
        </div>
        <input
          autoFocus
          className="input grow"
          spellCheck={false}
          value={url}
          placeholder="https://example.com"
          aria-label={r("url")}
          onChange={(e) => set({ url: e.target.value })}
        />
      </NetBar>
      {result?.failure && (
        <Callout tone="err" title={r(`failure_${result.failure.stage}`)}>
          <span className="selectable">{result.failure.detail}</span>
        </Callout>
      )}
      {!!result?.redirects.length && (
        <section>
          <h2>{r("redirects")}</h2>
          <ul>
            {result.redirects.map((x, i) => (
              <li key={i} className="record">
                <span className="mono dim">{x.status}</span>
                <span className="mono selectable grow">{x.url}</span>
                <span className="num faint">{duration(x.ms)}</span>
              </li>
            ))}
          </ul>
        </section>
      )}
      {res && (
        <>
          <section>
            <h2>
              <span className={`mono ${res.status < 400 ? "ok-text" : "err-text"}`}>{res.status}</span> {res.reason}{" "}
              <span className="dim plain">{res.version}</span>
            </h2>
            <p className="mono dim selectable">{res.url}</p>
          </section>
          <section>
            <h2>
              {r("timings")} <span className="dim plain num">{duration(res.timings.total_ms)}</span>
            </h2>
            <ul className="waterfall">
              {STAGES.map((s) => {
                const v = res.timings[s];
                if (v === null) return null;
                const left = start;
                start += v;
                const all = Math.max(1, res.timings.total_ms);
                return (
                  <li key={s}>
                    <span className="dim">{r(s)}</span>
                    <span className="lane">
                      <i style={{ left: `${(left / all) * 100}%`, width: `${Math.min(100, (v / all) * 100)}%` }} />
                    </span>
                    <span className="num">{duration(v)}</span>
                  </li>
                );
              })}
            </ul>
          </section>
          {result?.tls && (
            <section>
              <h2>{r("certificate")}</h2>
              <Values
                rows={[
                  { label: "TLS", value: [result.tls.version, result.tls.cipher].filter(Boolean).join(", ") },
                  {
                    label: r("status"),
                    value: result.tls.trusted ? r("trusted") : `${r("untrusted")} ${result.tls.problem ?? ""}`,
                  },
                  ...(cert
                    ? [
                        { label: r("subject"), value: cert.subject },
                        { label: r("issuer"), value: cert.issuer },
                        { label: r("not_before"), value: day(cert.not_before) },
                        { label: r("not_after"), value: day(cert.not_after) },
                      ]
                    : []),
                ]}
              />
            </section>
          )}
          <section>
            <h2>{r("security")}</h2>
            <ul className="checks">
              {res.security.map((s) => (
                <li key={s.name}>
                  {s.present ? <Check size={15} color="var(--ok)" /> : <X size={15} color="var(--text-3)" />}
                  <span className="mono grow">{s.name}</span>
                  <span className="dim">{r(s.present ? "present" : "absent")}</span>
                </li>
              ))}
            </ul>
          </section>
          <section>
            <h2>{r("headers")}</h2>
            <Values rows={res.headers.map((h, i) => ({ key: `${h.name}${i}`, label: h.name, value: h.value }))} />
          </section>
          {res.body.text && (
            <section>
              <h2>
                {r("body")} <span className="dim plain num">{bytes(res.body.bytes)}</span>{" "}
                {res.body.truncated && <span className="faint plain">{r("truncated")}</span>}
              </h2>
              <pre className="mono selectable http-body">{res.body.text.slice(0, 20_000)}</pre>
            </section>
          )}
        </>
      )}
    </div>
  );
}
