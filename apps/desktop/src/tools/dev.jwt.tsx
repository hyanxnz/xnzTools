import { CheckCircle, Warning, XCircle } from "@phosphor-icons/react";
import { useToolState } from "@/app/store";
import { relTime } from "@/lib/format";
import { errorText, getLang, t, tAny } from "@/lib/i18n";
import { useCall } from "@/lib/useCall";
import { Callout, Field, Switch } from "@/ui";
import { Blank } from "@/workbench/Pieces";
import { CodeOut, Split } from "@/workbench/Screen";
import type { TextJwtResult } from "./api/text";

const k = (s: string) => t(`dev.jwt.s.${s}`);

export default function Jwt() {
  const [{ token, secret, base64, pem }, set] = useToolState("dev.jwt", {
    token: "",
    secret: "",
    base64: false,
    pem: "",
  });
  const { data, error } = useCall<TextJwtResult>(
    "text.jwt",
    token.trim()
      ? { token: token.trim(), secret: secret || undefined, secret_base64: base64, public_key: pem.trim() || undefined }
      : null,
  );
  const hmac = data?.algorithm?.startsWith("HS") ?? true;
  const tone = (s: string) =>
    ["valid", "active", "no_expiry"].includes(s) ? (
      <CheckCircle size={17} color="var(--ok)" />
    ) : ["invalid", "expired", "none"].includes(s) ? (
      <XCircle size={17} color="var(--err)" />
    ) : (
      <Warning size={17} color="var(--warn)" />
    );
  return (
    <Split
      controls={
        <>
          <Field label="JWT">
            {({ id }) => (
              <textarea
                id={id}
                autoFocus
                className="input mono jwt"
                rows={9}
                spellCheck={false}
                placeholder="eyJhbGciOi…"
                value={token}
                onChange={(e) => set({ token: e.target.value })}
              />
            )}
          </Field>
          {hmac ? (
            <>
              <Field label={k("secret")} hint={k("secret_hint")}>
                {({ id }) => (
                  <input
                    id={id}
                    className="input mono"
                    type="password"
                    autoComplete="off"
                    value={secret}
                    onChange={(e) => set({ secret: e.target.value })}
                  />
                )}
              </Field>
              <Field label={k("secret_base64")} inline>
                {({ id }) => <Switch checked={base64} labelledBy={`${id}-l`} onChange={(v) => set({ base64: v })} />}
              </Field>
            </>
          ) : (
            <Field label={k("public_key")}>
              {({ id }) => (
                <textarea
                  id={id}
                  className="input mono jwt"
                  rows={6}
                  spellCheck={false}
                  placeholder="-----BEGIN PUBLIC KEY-----"
                  value={pem}
                  onChange={(e) => set({ pem: e.target.value })}
                />
              )}
            </Field>
          )}
        </>
      }
    >
      {error ? (
        <Callout tone="err" title={errorText(error)}>
          {error.detail}
        </Callout>
      ) : !data ? (
        <Blank title={k("empty")}>{k("local")}</Blank>
      ) : (
        <>
          <div className="row" style={{ gap: 24, flexWrap: "wrap" }} role="status">
            {[data.status, data.signature].map((s) => (
              <strong key={s} className="row" style={{ gap: 7 }}>
                {tone(s)} {t(`dev.jwt.r.${s}`)}
              </strong>
            ))}
            {data.algorithm && <span className="mono dim">{data.algorithm}</span>}
          </div>
          {data.signature_detail && (secret || pem) && <p className="dim selectable">{data.signature_detail}</p>}
          <dl className="claims">
            {data.claims.map((c) => (
              <div key={c.name}>
                <dt>
                  <span className="mono">{c.name}</span>{" "}
                  <span className="faint">{tAny([`dev.jwt.s.claim_${c.name}`], "")}</span>
                </dt>
                <dd className="selectable">
                  {c.seconds_from_now !== null && c.utc ? (
                    <>
                      {new Date(c.utc).toLocaleString(getLang(), { dateStyle: "medium", timeStyle: "medium" })}{" "}
                      <span className="faint">{relTime(Date.now() + c.seconds_from_now * 1000)}</span>
                    </>
                  ) : typeof c.value === "string" ? (
                    c.value
                  ) : (
                    JSON.stringify(c.value)
                  )}
                </dd>
              </div>
            ))}
          </dl>
          <h3>{k("header")}</h3>
          <CodeOut code={data.header_text} />
          <h3 style={{ marginTop: 16 }}>{k("payload")}</h3>
          <CodeOut code={data.payload_text} />
        </>
      )}
    </Split>
  );
}
