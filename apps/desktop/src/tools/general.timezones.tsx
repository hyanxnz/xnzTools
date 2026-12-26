import { ArrowCounterClockwise, Plus, X } from "@phosphor-icons/react";
import { useMemo, useState } from "react";
import { useToolState } from "@/app/store";
import { momentIn, offsetAt } from "@/lib/dates";
import { getLang, t } from "@/lib/i18n";
import { fold } from "@/lib/search";
import { Button, Dialog, IconButton } from "@/ui";

const HERE = Intl.DateTimeFormat().resolvedOptions().timeZone;
const k = (s: string) => t(`general.timezones.s.${s}`);
const PT: Record<string, string> = {
  Sao_Paulo: "São Paulo",
  New_York: "Nova York",
  Lisbon: "Lisboa",
  Tokyo: "Tóquio",
  London: "Londres",
  Paris: "Paris",
  Berlin: "Berlim",
  Rome: "Roma",
  Moscow: "Moscou",
  Mexico_City: "Cidade do México",
  Bogota: "Bogotá",
  Asuncion: "Assunção",
  Montevideo: "Montevidéu",
  Havana: "Havana",
  Vienna: "Viena",
  Zurich: "Zurique",
  Brussels: "Bruxelas",
  Copenhagen: "Copenhague",
  Stockholm: "Estocolmo",
  Warsaw: "Varsóvia",
  Prague: "Praga",
  Athens: "Atenas",
  Istanbul: "Istambul",
  Jerusalem: "Jerusalém",
  Cairo: "Cairo",
  Johannesburg: "Joanesburgo",
  Singapore: "Singapura",
  Seoul: "Seul",
  Shanghai: "Xangai",
  Kolkata: "Calcutá",
  Calcutta: "Calcutá",
  Sydney: "Sydney",
  Belem: "Belém",
  Cuiaba: "Cuiabá",
  Maceio: "Maceió",
  Araguaina: "Araguaína",
  Eirunepe: "Eirunepé",
  Santarem: "Santarém",
  Noronha: "Fernando de Noronha",
  Luxembourg: "Luxemburgo",
  Bucharest: "Bucareste",
  Belgrade: "Belgrado",
  Tehran: "Teerã",
  Baghdad: "Bagdá",
  Riyadh: "Riad",
  Bangkok: "Bangcoc",
  Hong_Kong: "Hong Kong",
  Algiers: "Argel",
  Nairobi: "Nairóbi",
  Azores: "Açores",
  Cape_Verde: "Cabo Verde",
  Edmonton: "Edmonton",
};
const city = (z: string) => {
  const last = z.split("/").pop()!;
  return (getLang() === "pt-BR" && PT[last]) || last.replaceAll("_", " ");
};
const wall = (zone: string, at: number) => new Date(at + offsetAt(zone, at) * 60_000).toISOString().slice(0, 16);

export default function TimeZones() {
  const [{ zones, at }, set] = useToolState("general.timezones", {
    zones: [HERE, ...["America/New_York", "Europe/Lisbon", "Asia/Tokyo", "UTC"].filter((z) => z !== HERE)],
    at: Math.floor(Date.now() / 60_000) * 60_000,
  });
  const [adding, setAdding] = useState(false);
  const [q, setQ] = useState("");
  const all = useMemo(() => ["UTC", ...Intl.supportedValuesOf("timeZone")], []);
  const found = all
    .filter((z) => !zones.includes(z) && fold(`${z.replaceAll("_", " ")} ${city(z)}`).includes(fold(q.trim())))
    .slice(0, 60);
  const baseDay = wall(zones[0] ?? "UTC", at).slice(0, 10);
  const offset = (z: string) => {
    const m = offsetAt(z, at);
    return `UTC${m < 0 ? "−" : "+"}${Math.floor(Math.abs(m) / 60)}${m % 60 ? `:${String(Math.abs(m) % 60).padStart(2, "0")}` : ""}`;
  };
  return (
    <div className="screen scroll">
      <div className="row">
        <p className="dim grow">{k("hint")}</p>
        <Button
          small
          icon={<ArrowCounterClockwise size={14} />}
          onClick={() => set({ at: Math.floor(Date.now() / 60_000) * 60_000 })}
        >
          {k("now")}
        </Button>
        <Button small icon={<Plus size={14} />} onClick={() => setAdding(true)}>
          {k("add")}
        </Button>
      </div>
      <ul className="zones">
        {zones.map((z) => {
          const local = wall(z, at);
          const hour = Number(local.slice(11, 13));
          const diff = Math.round((Date.parse(local.slice(0, 10)) - Date.parse(baseDay)) / 86_400_000);
          return (
            <li key={z}>
              <span className="grow stack" style={{ gap: 0 }}>
                <strong>{city(z)}</strong>
                <span className="faint">
                  {offset(z)}
                  {diff !== 0 && `, ${t(diff > 0 ? "general.timezones.s.next_day" : "general.timezones.s.prev_day")}`}
                </span>
              </span>
              {/* Working hours at a glance: filled from 9 to 18, thin otherwise. */}
              <span className="hours" aria-hidden>
                {Array.from({ length: 24 }, (_, h) => (
                  <i key={h} data-work={(h >= 9 && h < 18) || undefined} data-now={h === hour || undefined} />
                ))}
              </span>
              <input
                type="datetime-local"
                className="input mono"
                style={{ width: 190 }}
                aria-label={city(z)}
                value={local}
                onChange={(e) => {
                  const m = momentIn(z, e.target.value);
                  if (m !== null) set({ at: m });
                }}
              />
              <IconButton
                small
                label={k("remove")}
                icon={<X size={13} />}
                disabled={zones.length === 1}
                onClick={() => set({ zones: zones.filter((x) => x !== z) })}
              />
            </li>
          );
        })}
      </ul>
      {adding && (
        <Dialog title={k("add")} onClose={() => setAdding(false)}>
          <input
            autoFocus
            className="input"
            value={q}
            placeholder={t("ui.filter")}
            aria-label={t("ui.filter")}
            onChange={(e) => setQ(e.target.value)}
          />
          <ul className="picker scroll">
            {found.map((z) => (
              <li key={z}>
                <button
                  type="button"
                  className="menu-item"
                  onClick={() => {
                    set({ zones: [...zones, z] });
                    setAdding(false);
                    setQ("");
                  }}
                >
                  <span className="grow">{city(z)}</span>
                  <span className="faint">{z.split("/").slice(0, -1).join(", ")}</span>
                  <span className="num" lang={getLang()}>
                    {wall(z, at).slice(11)}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        </Dialog>
      )}
    </div>
  );
}
