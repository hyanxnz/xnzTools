/** Texts that phones understand when they read a QR code. */
const esc = (s: string) => s.replace(/([\\;,":])/g, "\\$1");

export const wifi = (w: { ssid: string; password: string; security: string; hidden: boolean }) =>
  `WIFI:T:${w.security};S:${esc(w.ssid)};${w.security === "nopass" ? "" : `P:${esc(w.password)};`}${w.hidden ? "H:true;" : ""};`;

const line = (s: string) =>
  s
    .replace(/\\/g, "\\\\")
    .replace(/\r?\n/g, "\\n")
    .replace(/([;,])/g, "\\$1");
export const vcard = (c: { name: string; phone: string; email: string; org: string; url: string }) =>
  [
    "BEGIN:VCARD",
    "VERSION:3.0",
    `N:${line(c.name)};;;;`,
    `FN:${line(c.name)}`,
    c.org && `ORG:${line(c.org)}`,
    c.phone && `TEL:${line(c.phone)}`,
    c.email && `EMAIL:${line(c.email)}`,
    c.url && `URL:${c.url.trim()}`,
    "END:VCARD",
  ]
    .filter(Boolean)
    .join("\r\n");
