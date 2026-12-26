import { useToolState } from "@/app/store";
import { t } from "@/lib/i18n";
import { vcard, wifi } from "@/lib/qr";
import { useCall } from "@/lib/useCall";
import { Field, Segmented, Select, Switch } from "@/ui";
import { CodeScreen, LOOK, type Look, LookFields, lookArgs } from "@/workbench/CodeScreen";
import type { TextQrResult } from "./api/text";

const k = (s: string, a?: Record<string, string | number>) => t(`general.qr.s.${s}`, a);

export default function Qr() {
  const [s, set] = useToolState("general.qr", {
    kind: "text",
    text: "",
    ecc: "M",
    look: LOOK as Look,
    wifi: { ssid: "", password: "", security: "WPA", hidden: false },
    card: { name: "", phone: "", email: "", org: "", url: "" },
  });
  const text =
    s.kind === "wifi"
      ? s.wifi.ssid
        ? wifi(s.wifi)
        : ""
      : s.kind === "card"
        ? s.card.name
          ? vcard(s.card)
          : ""
        : s.text;
  const args = { text, ecc: s.ecc, ...lookArgs(s.look) };
  const { data, error } = useCall<TextQrResult>("text.qr", text ? args : null, 60);
  const field = (label: string, value: string, onChange: (v: string) => void, type = "text") => (
    <Field label={label}>
      {({ id }) => (
        <input
          id={id}
          className="input"
          type={type}
          autoComplete="off"
          spellCheck={false}
          value={value}
          onChange={(e) => onChange(e.target.value)}
        />
      )}
    </Field>
  );
  return (
    <CodeScreen
      tool="text.qr"
      name="qr-code"
      args={args}
      data={data}
      error={error}
      caption={data && <span className="num dim">{k("version", { v: data.version, n: data.modules })}</span>}
      controls={
        <>
          <Segmented
            label={k("content")}
            value={s.kind}
            onChange={(kind) => set({ kind })}
            options={["text", "wifi", "card"].map((v) => ({ value: v, label: k(v) }))}
          />
          {s.kind === "text" && (
            <textarea
              autoFocus
              className="input"
              rows={5}
              aria-label={k("text")}
              placeholder="https://…"
              value={s.text}
              onChange={(e) => set({ text: e.target.value })}
            />
          )}
          {s.kind === "wifi" && (
            <>
              {field(t("general.scan.r.ssid"), s.wifi.ssid, (ssid) => set({ wifi: { ...s.wifi, ssid } }))}
              <Field label={t("general.scan.r.security")}>
                {({ id }) => (
                  <Select
                    id={id}
                    value={s.wifi.security}
                    options={[
                      { value: "WPA", label: "WPA, WPA2, WPA3" },
                      { value: "WEP", label: "WEP" },
                      { value: "nopass", label: k("open_network") },
                    ]}
                    onChange={(security) => set({ wifi: { ...s.wifi, security } })}
                  />
                )}
              </Field>
              {s.wifi.security !== "nopass" &&
                field(t("p.password"), s.wifi.password, (password) => set({ wifi: { ...s.wifi, password } }))}
              <Field label={t("general.scan.r.hidden")} inline>
                {({ id }) => (
                  <Switch
                    checked={s.wifi.hidden}
                    labelledBy={`${id}-l`}
                    onChange={(hidden) => set({ wifi: { ...s.wifi, hidden } })}
                  />
                )}
              </Field>
            </>
          )}
          {s.kind === "card" && (
            <>
              {field(t("ui.name"), s.card.name, (name) => set({ card: { ...s.card, name } }))}
              {field(t("general.scan.r.phone"), s.card.phone, (phone) => set({ card: { ...s.card, phone } }), "tel")}
              {field(t("general.scan.r.email"), s.card.email, (email) => set({ card: { ...s.card, email } }), "email")}
              {field(k("org"), s.card.org, (org) => set({ card: { ...s.card, org } }))}
              {field("Site", s.card.url, (url) => set({ card: { ...s.card, url } }), "url")}
            </>
          )}
          <Field label={k("ecc")} hint={k("ecc_hint")}>
            {() => (
              <Segmented
                label={k("ecc")}
                value={s.ecc}
                onChange={(ecc) => set({ ecc })}
                options={[
                  ["L", "7%"],
                  ["M", "15%"],
                  ["Q", "25%"],
                  ["H", "30%"],
                ].map(([value, label]) => ({ value: value!, label }))}
              />
            )}
          </Field>
          <LookFields look={s.look} onChange={(l) => set({ look: { ...s.look, ...l } })} />
        </>
      }
    />
  );
}
