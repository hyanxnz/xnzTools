import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react()],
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
