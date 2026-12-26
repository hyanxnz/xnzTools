/** Arithmetic for the search box and calculators. A tiny recursive-descent parser; never `eval`. */

const FUNCS: Record<string, (x: number) => number> = {
  sqrt: Math.sqrt,
  raiz: Math.sqrt,
  abs: Math.abs,
  sin: Math.sin,
  sen: Math.sin,
  cos: Math.cos,
  tan: Math.tan,
  ln: Math.log,
  log: Math.log10,
  round: Math.round,
  floor: Math.floor,
  ceil: Math.ceil,
};
const CONSTS: Record<string, number> = { pi: Math.PI, e: Math.E };

/** Returns null for anything that is not a complete, finite expression. */
export function evaluate(input: string): number | null {
  // Accept 1.234,56 and 1,234.56; a lone comma is a decimal separator.
  const src = input
    .toLowerCase()
    .replace(/(\d)\.(?=\d{3}(?:\D|$))(?=[\d.]*,)/g, "$1")
    .replace(/(\d),(?=\d{3}(?:\D|$))(?=[\d,]*\.\d)/g, "$1")
    .replace(/(\d),(\d)/g, "$1.$2")
    .replace(/[×x](?=\s*[\d(])/g, "*")
    .replace(/÷/g, "/")
    .replace(/\*\*/g, "^")
    .replace(/−/g, "-")
    // "15% of 200", in either language.
    .replace(/%\s*(?:of|de|do|da)\s+(?=[\d(])/g, "%*");
  let i = 0;
  let depth = 0;
  const ws = () => {
    while (src[i] === " ") i++;
  };
  const eat = (c: string) => {
    ws();
    if (src[i] !== c) return false;
    i++;
    return true;
  };
  function sum(): number {
    let v = product();
    for (;;) {
      if (eat("+")) v = percentOf(v, 1);
      else if (eat("-")) v = percentOf(v, -1);
      else return v;
    }
  }
  /** `200 + 10%` means 220, as on a pocket calculator. */
  function percentOf(base: number, sign: 1 | -1): number {
    const at = i;
    const m = /^\s*(\d+(?:\.\d+)?)\s*%(?!\s*[\d(])/.exec(src.slice(i));
    if (m) {
      i = at + m[0].length;
      return base + (sign * base * Number(m[1])) / 100;
    }
    return base + sign * product();
  }
  function product(): number {
    let v = unary();
    for (;;) {
      if (eat("*")) v *= unary();
      else if (eat("/")) v /= unary();
      else return v;
    }
  }
  function unary(): number {
    if (eat("-")) return -unary();
    if (eat("+")) return unary();
    return power();
  }
  function power(): number {
    const v = postfix();
    return eat("^") ? v ** unary() : v;
  }
  function postfix(): number {
    let v = atom();
    while (eat("%")) v /= 100;
    return v;
  }
  function atom(): number {
    if (++depth > 200) throw new Error("too deep");
    ws();
    if (eat("(")) {
      const v = sum();
      if (!eat(")")) throw new Error(")");
      depth--;
      return v;
    }
    const n = /^(0x[\da-f]+|0b[01]+|\d+(?:\.\d+)?(?:e[+-]?\d+)?|\.\d+)/.exec(src.slice(i));
    if (n?.[0]) {
      i += n[0].length;
      depth--;
      return Number(n[0]);
    }
    const id = /^[a-z]+/.exec(src.slice(i))?.[0];
    if (!id) throw new Error("atom");
    i += id.length;
    depth--;
    const f = FUNCS[id];
    if (f) {
      if (!eat("(")) throw new Error("(");
      const v = f(sum());
      if (!eat(")")) throw new Error(")");
      return v;
    }
    const c = CONSTS[id];
    if (c === undefined) throw new Error(id);
    return c;
  }
  try {
    const v = sum();
    ws();
    return i === src.length && Number.isFinite(v) ? v : null;
  } catch {
    return null;
  }
}

/** Hides binary floating-point noise (0.1 + 0.2) without losing real precision. */
export const tidy = (v: number) => Number(v.toPrecision(12));
