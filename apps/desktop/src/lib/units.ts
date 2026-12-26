import { fold } from "./search";

export interface Unit {
  id: string;
  /** Names people type, first one is the symbol shown. */
  names: string[];
  /** Multiplier to the base unit, or a pair of functions for affine scales. */
  to: number | { toBase: (v: number) => number; fromBase: (v: number) => number };
}

const u = (id: string, to: Unit["to"], ...names: string[]): Unit => ({ id, names, to });
const DAY = 86400;

export const UNITS: Record<string, Unit[]> = {
  length: [
    u("mm", 0.001, "mm", "milimetro", "milimetros", "millimeter", "millimeters"),
    u("cm", 0.01, "cm", "centimetro", "centimetros", "centimeter", "centimeters"),
    u("m", 1, "m", "metro", "metros", "meter", "meters"),
    u("km", 1000, "km", "quilometro", "quilometros", "kilometer", "kilometers"),
    u("in", 0.0254, "in", "pol", "polegada", "polegadas", "inch", "inches"),
    u("ft", 0.3048, "ft", "pe", "pes", "foot", "feet"),
    u("yd", 0.9144, "yd", "jarda", "jardas", "yard", "yards"),
    u("mi", 1609.344, "mi", "milha", "milhas", "mile", "miles"),
    u("nmi", 1852, "nmi", "milha nautica", "milhas nauticas", "nautical mile", "nautical miles"),
  ],
  mass: [
    u("mg", 1e-6, "mg", "miligrama", "miligramas", "milligram", "milligrams"),
    u("g", 0.001, "g", "grama", "gramas", "gram", "grams"),
    u("kg", 1, "kg", "quilo", "quilos", "quilograma", "quilogramas", "kilogram", "kilograms"),
    u("t", 1000, "t", "tonelada", "toneladas", "tonne", "tonnes"),
    u("oz", 0.028349523125, "oz", "onca", "oncas", "ounce", "ounces"),
    u("lb", 0.45359237, "lb", "lbs", "libra", "libras", "pound", "pounds"),
    u("arroba", 14.688, "@", "arroba", "arrobas"),
  ],
  temperature: [
    u("c", { toBase: (v) => v + 273.15, fromBase: (v) => v - 273.15 }, "°C", "c", "celsius"),
    u(
      "f",
      { toBase: (v) => ((v - 32) * 5) / 9 + 273.15, fromBase: (v) => ((v - 273.15) * 9) / 5 + 32 },
      "°F",
      "f",
      "fahrenheit",
    ),
    u("k", 1, "K", "kelvin"),
  ],
  area: [
    u("cm2", 1e-4, "cm²", "cm2"),
    u("m2", 1, "m²", "m2", "metro quadrado", "metros quadrados", "square meters"),
    u("ha", 1e4, "ha", "hectare", "hectares"),
    u("km2", 1e6, "km²", "km2"),
    u("ft2", 0.09290304, "ft²", "ft2", "sqft", "pes quadrados", "square feet"),
    u("acre", 4046.8564224, "ac", "acre", "acres"),
    u("alqueire_sp", 24200, "alq (SP)", "alqueire", "alqueires", "alqueire paulista"),
    u("alqueire_mg", 48400, "alq (MG)", "alqueire mineiro"),
  ],
  volume: [
    u("ml", 0.001, "ml", "mililitro", "mililitros", "milliliter", "milliliters"),
    u("l", 1, "l", "litro", "litros", "liter", "liters"),
    u("m3", 1000, "m³", "m3", "metro cubico", "metros cubicos"),
    u("tsp", 0.00492892159375, "tsp", "colher de cha", "teaspoon", "teaspoons"),
    u("tbsp", 0.01478676478125, "tbsp", "colher de sopa", "tablespoon", "tablespoons"),
    u("cup", 0.2365882365, "cup", "xicara", "xicaras", "cups"),
    u("floz", 0.0295735295625, "fl oz", "floz"),
    u("gal", 3.785411784, "gal", "galao", "galoes", "gallon", "gallons"),
  ],
  speed: [
    u("mps", 1, "m/s"),
    u("kmh", 1 / 3.6, "km/h", "kmh", "kph"),
    u("mph", 0.44704, "mph", "mi/h"),
    u("kn", 1852 / 3600, "kn", "nos", "knots"),
  ],
  time: [
    u("ms", 0.001, "ms", "milissegundo", "milissegundos", "milliseconds"),
    u("s", 1, "s", "seg", "segundo", "segundos", "second", "seconds"),
    u("min", 60, "min", "minuto", "minutos", "minute", "minutes"),
    u("h", 3600, "h", "hora", "horas", "hour", "hours"),
    u("d", DAY, "d", "dia", "dias", "day", "days"),
    u("wk", 7 * DAY, "sem", "semana", "semanas", "week", "weeks"),
    u("yr", 365.25 * DAY, "a", "ano", "anos", "year", "years"),
  ],
  data: [
    u("bit", 1 / 8, "bit", "bits"),
    u("B", 1, "B", "byte", "bytes"),
    u("kB", 1e3, "kB", "kb"),
    u("MB", 1e6, "MB", "mb"),
    u("GB", 1e9, "GB", "gb"),
    u("TB", 1e12, "TB", "tb"),
    u("KiB", 1024, "KiB", "kib"),
    u("MiB", 1024 ** 2, "MiB", "mib"),
    u("GiB", 1024 ** 3, "GiB", "gib"),
    u("TiB", 1024 ** 4, "TiB", "tib"),
  ],
  data_rate: [
    u("kbps", 1e3 / 8, "kbps", "kbit/s"),
    u("Mbps", 1e6 / 8, "Mbps", "mbps", "mbit/s", "mega", "megas"),
    u("Gbps", 1e9 / 8, "Gbps", "gbps"),
    u("MBps", 1e6, "MB/s", "mb/s"),
  ],
  pressure: [
    u("pa", 1, "Pa", "pascal"),
    u("kpa", 1000, "kPa", "kpa"),
    u("bar", 1e5, "bar"),
    u("psi", 6894.757293168, "psi"),
    u("atm", 101325, "atm"),
    u("mmhg", 133.322387415, "mmHg", "mmhg"),
  ],
  energy: [
    u("j", 1, "J", "joule", "joules"),
    u("kj", 1000, "kJ", "kj"),
    u("cal", 4.184, "cal", "caloria", "calorias"),
    u("kcal", 4184, "kcal", "quilocaloria", "quilocalorias"),
    u("wh", 3600, "Wh", "wh"),
    u("kwh", 3.6e6, "kWh", "kwh"),
    u("btu", 1055.05585262, "BTU", "btu"),
  ],
  power: [
    u("w", 1, "W", "watt", "watts"),
    u("kw", 1000, "kW", "kw"),
    u("cv", 735.49875, "cv", "cavalo", "cavalos"),
    u("hp", 745.69987158227, "hp", "horsepower"),
    u("btuh", 0.29307107017, "BTU/h", "btu/h"),
  ],
  fuel: [
    u("kml", 1, "km/l", "kml"),
    u("l100", { toBase: (v) => 100 / v, fromBase: (v) => 100 / v }, "l/100km", "l/100 km"),
    u("mpg", 0.425143707, "mpg"),
  ],
  angle: [
    u("deg", 1, "°", "grau", "graus", "deg", "degrees"),
    u("rad", 180 / Math.PI, "rad", "radianos", "radians"),
    u("grad", 0.9, "gon", "grado", "grados"),
    u("turn", 360, "volta", "voltas", "turn", "turns"),
  ],
};

export function convert(v: number, from: Unit, to: Unit): number {
  const base = typeof from.to === "number" ? v * from.to : from.to.toBase(v);
  return typeof to.to === "number" ? base / to.to : to.to.fromBase(base);
}

const find = (name: string): { dim: string; unit: Unit }[] => {
  const n = fold(name.trim());
  const exact: { dim: string; unit: Unit }[] = [];
  for (const [dim, list] of Object.entries(UNITS))
    for (const unit of list) if (unit.names.some((x) => fold(x) === n)) exact.push({ dim, unit });
  return exact;
};

/** Understands `10 km em milhas`, `72f to c`, `5,5 pol cm`. */
export function parseConversion(
  q: string,
): { value: number; from: Unit; to: Unit; result: number; dim: string } | null {
  const m =
    /^\s*(-?[\d.,]+)\s*(.+?)\s+(?:em|para|pra|to|in|into|as|=|->)\s+(.+?)\s*$/i.exec(q) ??
    /^\s*(-?[\d.,]+)\s*([^\s\d]+)\s+([^\s\d]+)\s*$/.exec(q);
  if (!m?.[1] || !m[2] || !m[3]) return null;
  const value = Number(m[1].replace(",", "."));
  if (!Number.isFinite(value)) return null;
  for (const a of find(m[2]))
    for (const b of find(m[3]))
      if (a.dim === b.dim)
        return { value, from: a.unit, to: b.unit, result: convert(value, a.unit, b.unit), dim: a.dim };
  return null;
}
