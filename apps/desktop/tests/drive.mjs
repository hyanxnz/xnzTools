// Drives the real app through WebView2's debugging port. Start the app first with
//   WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9333  XNZ_DATA_DIR=<temp folder>
// then:  node tests/drive.mjs <out dir> <script.mjs>
// The script exports `default async ({ page, shot, go, call, sleep })`.
import { execFile } from "node:child_process";
import { mkdirSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { promisify } from "node:util";
import { chromium } from "playwright-core";

const [out, script] = process.argv.slice(2);
mkdirSync(out, { recursive: true });
const browser = await chromium.connectOverCDP(`http://127.0.0.1:${process.env.CDP_PORT ?? 9333}`);
/** The page behind one of the app's windows: "main" or "launcher". */
const windowPage = async (label) => {
  for (const p of browser.contexts().flatMap((c) => c.pages()))
    if ((await p.evaluate(() => window.__TAURI_INTERNALS__?.metadata.currentWindow.label)) === label) return p;
};
const page = await windowPage("main");
page.setDefaultTimeout(8000);
const errors = [];
page.on("pageerror", (e) => errors.push(`pageerror ${e.message}`));
page.on("console", (m) => ["error", "warning"].includes(m.type()) && errors.push(`${m.type()} ${m.text()}`));
const invoke = (cmd, args) => page.evaluate(([c, a]) => window.__TAURI_INTERNALS__.invoke(c, a), [cmd, args]);
const tools = {
  page,
  windowPage,
  invoke,
  sleep: (ms) => new Promise((r) => setTimeout(r, ms)),
  shot: async (name) => page.screenshot({ path: `${out}/${name}.png` }),
  /** Delivers files the way Explorer does: a second launch hands them to the running app. */
  open: (...paths) => promisify(execFile)(process.env.XNZ_EXE ?? "../../target/debug/xnzTools.exe", paths),
};
try {
  await (await import(pathToFileURL(resolve(script)).href)).default(tools);
} finally {
  if (errors.length) console.log(`console:\n${[...new Set(errors)].slice(0, 30).join("\n")}`);
  await browser.close();
}
