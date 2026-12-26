// Renders src/assets/mark.svg into the icon files Tauri bundles. Run after changing the mark:
//   node scripts/icons.mjs
import { readFileSync, writeFileSync } from "node:fs";
import { chromium } from "playwright-core";

const svg = readFileSync("src/assets/mark.svg", "utf8");
const sizes = [16, 20, 24, 32, 40, 48, 64, 128, 256];
const browser = await chromium.launch({ channel: "msedge" });
const page = await browser.newPage({ viewport: { width: 256, height: 256 } });
const png = {};
for (const s of sizes) {
  await page.setContent(`<style>*{margin:0}svg{display:block;width:${s}px;height:${s}px}</style>${svg}`);
  png[s] = await page.screenshot({ omitBackground: true, clip: { x: 0, y: 0, width: s, height: s } });
}
await browser.close();

// ICO: a directory of PNG images.
const head = Buffer.alloc(6 + 16 * sizes.length);
head.writeUInt16LE(1, 2);
head.writeUInt16LE(sizes.length, 4);
let offset = head.length;
sizes.forEach((s, i) => {
  const at = 6 + 16 * i;
  head.writeUInt8(s % 256, at);
  head.writeUInt8(s % 256, at + 1);
  head.writeUInt16LE(1, at + 4);
  head.writeUInt16LE(32, at + 6);
  head.writeUInt32LE(png[s].length, at + 8);
  head.writeUInt32LE(offset, at + 12);
  offset += png[s].length;
});
const out = "src-tauri/icons";
writeFileSync(`${out}/icon.ico`, Buffer.concat([head, ...sizes.map((s) => png[s])]));
writeFileSync(`${out}/32x32.png`, png[32]);
writeFileSync(`${out}/128x128.png`, png[128]);
