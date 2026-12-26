import "@/ui/base.css";
import "@/ui/controls.css";
import "@/app/shell.css";
import "@/workbench/workbench.css";
import "@/workbench/screens.css";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { createRoot } from "react-dom/client";
import { App } from "@/app/App";
import { startJobs } from "@/app/jobs";
import { Launcher } from "@/app/Launcher";
import { go, openTool, receive, start, updateSettings, useApp } from "@/app/store";
import { preloadBenches } from "@/app/ToolView";
import { ipc } from "@/lib/ipc";

const root = createRoot(document.getElementById("root") as HTMLElement);
const launcher = getCurrentWindow().label === "launcher";

// The webview's own menu and reload shortcuts make no sense in an app; text fields keep their menu.
addEventListener("contextmenu", (e) => {
  if (!(e.target as Element).closest?.("input, textarea, .cm-editor, .selectable")) e.preventDefault();
});
if (import.meta.env.PROD)
  addEventListener("keydown", (e) => {
    if (e.key === "F5" || (e.ctrlKey && e.key.toLowerCase() === "r" && !e.shiftKey)) e.preventDefault();
  });

/** Windows are created hidden and shown once there is something to see, so they never flash white. */
function show() {
  let done = false;
  const ready = () => {
    if (!done) void ipc.ready();
    done = true;
  };
  requestAnimationFrame(ready);
  // A hidden page may never be asked to draw.
  setTimeout(ready, 150);
}

// Handles for tests/drive.mjs. Not part of the built app.
if (import.meta.env.DEV) Object.assign(window, { xnz: { useApp, openTool, updateSettings, go, receive } });

const boot = await start();
if (launcher) {
  root.render(<Launcher />);
  show();
} else {
  await startJobs();
  root.render(<App />);
  show();
  preloadBenches();
  if (boot.open.length) void receive(boot.open);
}
