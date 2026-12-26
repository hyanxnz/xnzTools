import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vite";

/** Phosphor ships six weights of every icon in one module; the interface draws three of them. */
const usedIconWeights: Plugin = {
  name: "used-icon-weights",
  apply: "build",
  transform(code, id) {
    if (!/@phosphor-icons.react.dist.defs/.test(id)) return;
    return { code: code.replace(/^ {2}\[\n {4}"(?:duotone|light|thin)",\n[\s\S]*?\n {2}\],?\n/gm, ""), map: null };
  },
};

export default defineConfig({
  plugins: [react(), usedIconWeights],
  resolve: { alias: { "@": new URL("./src", import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, "$1") } },
  clearScreen: false,
  server: {
    port: 5183,
    strictPort: true,
    fs: { allow: ["../.."] },
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    // WebView2 is evergreen; WebKitGTK/WKWebView baselines are handled when those ports start.
    target: ["chrome120", "safari17"],
    assetsInlineLimit: 0,
  },
  test: { environment: "jsdom", include: ["src/**/*.test.{ts,tsx}"] },
} as Parameters<typeof defineConfig>[0]);
