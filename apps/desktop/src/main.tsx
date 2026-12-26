import "@/ui/base.css";
import "@/ui/controls.css";
import "@/app/shell.css";
import "@/workbench/workbench.css";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { createRoot } from "react-dom/client";
import { App } from "@/app/App";
import { startJobs } from "@/app/jobs";
import { Launcher } from "@/app/Launcher";
import { receive, start } from "@/app/store";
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

const boot = await start();
if (launcher) root.render(<Launcher />);
else {
  await startJobs();
  root.render(<App />);
  // The window is created hidden and shown once there is something to see, so it never flashes white.
  requestAnimationFrame(() => void ipc.ready());
  if (boot.open.length) void receive(boot.open);
}
