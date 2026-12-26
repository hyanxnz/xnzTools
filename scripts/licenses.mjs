// Lists everything that ends up in the binaries, refuses licences we can't ship under MIT, and writes
// THIRD_PARTY_LICENSES.txt.   node scripts/licenses.mjs [--check]
import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const OK = new Set(["MIT", "MIT-0", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "0BSD", "Unlicense", "CC0-1.0", "BSL-1.0", "Unicode-3.0", "Unicode-DFS-2016", "OFL-1.1", "bzip2-1.0.6", "NCSA", "WTFPL", "libpng-2.0", "FTL", "IJG"]);
// File-level copyleft: fine unmodified, as long as the source is named, which the list does.
const NOTICE = new Set(["MPL-2.0", "CDLA-Permissive-2.0"]);

/** Whether some reading of an SPDX expression uses only accepted licences. */
export function allowed(expr) {
  const tokens = expr.replaceAll("/", " OR ").replaceAll("(", " ( ").replaceAll(")", " ) ").trim().split(/\s+/);
  let i = 0;
  const atom = () => {
    if (tokens[i] === "(") {
      i++;
      const v = or();
      i++;
      return v;
    }
    let id = tokens[i++];
    if (tokens[i] === "WITH") id += ` WITH ${tokens[(i += 2) - 1]}`;
    return OK.has(id) || NOTICE.has(id);
  };
  const and = () => {
    let v = atom();
    while (tokens[i] === "AND") {
      i++;
      v = atom() && v;
    }
    return v;
  };
  const or = () => {
    let v = and();
    while (tokens[i] === "OR") {
      i++;
      v = and() || v;
    }
    return v;
  };
  return or();
}

const texts = (dir) =>
  existsSync(dir)
    ? readdirSync(dir)
        .filter((f) => /^(licen[cs]e|copying|notice|copyright|ofl)/i.test(f) && !/\.(rs|js|json)$/i.test(f))
        .map((f) => { try { return readFileSync(join(dir, f), "utf8").replace(/\r\n/g, "\n").trim(); } catch { return ""; } })
        .filter(Boolean)
    : [];

const run = (cmd, args, opt) => execFileSync(cmd, args, { cwd: root, encoding: "utf8", maxBuffer: 1 << 28, ...opt });
const meta = JSON.parse(run("cargo", ["metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"]));
const byId = new Map(meta.packages.map((p) => [p.id, p]));
const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
const seen = new Set();
const queue = meta.packages.filter((p) => !p.source).map((p) => p.id);
while (queue.length) {
  const id = queue.pop();
  if (seen.has(id)) continue;
  seen.add(id);
  // Build scripts, proc macros' own trees and dev-dependencies are not in the binary, except that macros are cheap to list.
  for (const d of nodes.get(id).deps) if (d.dep_kinds.some((k) => k.kind === null)) queue.push(d.pkg);
}
const items = [...seen].map((id) => byId.get(id)).filter((p) => p.source)
  .map((p) => ({ name: p.name, version: p.version, license: p.license ?? "", url: p.repository ?? "", texts: texts(dirname(p.manifest_path)), file: p.license_file }));

const lock = JSON.parse(readFileSync(join(root, "apps/desktop/package-lock.json"), "utf8")).packages;
for (const [path, p] of Object.entries(lock)) {
  if (!path || p.dev || p.optional) continue;
  const dir = join(root, "apps/desktop", path);
  if (!existsSync(dir)) continue;
  const pkg = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
  items.push({ name: pkg.name, version: pkg.version, license: String(p.license ?? pkg.license ?? ""), url: typeof pkg.repository === "string" ? pkg.repository : (pkg.repository?.url ?? ""), texts: texts(dir) });
}
items.sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));

const bad = items.filter((x) => !(x.license && allowed(x.license)));
for (const x of bad) console.error(`not accepted: ${x.name} ${x.version}  "${x.license}"${x.file ? ` (${x.file})` : ""}`);
const count = {};
for (const x of items) count[x.license] = (count[x.license] ?? 0) + 1;
console.log(`${items.length} packages`);
if (process.argv.includes("--check")) for (const [l, n] of Object.entries(count).sort((a, b) => b[1] - a[1])) console.log(`${String(n).padStart(5)}  ${l}`);

const same = new Map();
for (const x of items) for (const t of x.texts) same.set(t, [...(same.get(t) ?? []), `${x.name} ${x.version}`]);
const extra = readFileSync(join(root, "scripts/extra-notices.txt"), "utf8").trim();
const line = "=".repeat(78);
const out = `xnzTools is distributed under the MIT license (see LICENSE). It includes the software below.

${items.map((x) => `${x.name} ${x.version}  ${x.license}  ${x.url}`).join("\n")}

${line}\n${extra}\n
${[...same].map(([t, who]) => `${line}\n${[...new Set(who)].join(", ")}\n\n${t}`).join("\n\n")}
`;
if (!process.argv.includes("--check")) writeFileSync(join(root, "THIRD_PARTY_LICENSES.txt"), out);
process.exit(bad.length ? 1 : 0);
