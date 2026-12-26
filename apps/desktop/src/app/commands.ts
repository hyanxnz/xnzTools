import { getLang, t } from "@/lib/i18n";
import { call, ipc } from "@/lib/ipc";
import {
  addFiles,
  addWorkflowFiles,
  go,
  goBack,
  goForward,
  receive,
  toast,
  toastError,
  toggleFavorite,
  updateSettings,
  useApp,
} from "./store";

export interface Command {
  id: string;
  /** Default shortcut; empty when it has none. */
  key: string;
  run: () => void;
  /** Reachable only by shortcut: listing it in the search box would make no sense. */
  keyOnly?: boolean;
}

const get = useApp.getState;

export async function pickIntoCurrent() {
  const { route, tools } = get();
  const spec = route.view === "tool" ? tools.get(route.id) : undefined;
  const paths = await ipc.pickFiles(spec ? spec.accepts.filter((k) => k !== "any" && k !== "folder") : []);
  if (!paths.length) return;
  if (spec?.accepts.length) await addFiles(spec.id, paths);
  else if (route.view === "workflow") addWorkflowFiles(await ipc.listFiles(paths, ["any"]));
  else await receive(paths);
}

export interface Clip {
  files: string[];
  text?: string;
  has_image: boolean;
  image_path?: string;
}
export async function pasteFiles() {
  try {
    const c = await call<Clip>("clipboard.read", { image: true });
    const paths = c.files.length ? c.files : c.image_path ? [c.image_path] : [];
    if (paths.length) await receive(paths);
    else toast(t("ui.clipboard_no_files"), { tone: "err" });
  } catch (e) {
    toastError(e);
  }
}

export const COMMANDS: Command[] = [
  { id: "palette", key: "Ctrl+K", run: () => useApp.setState((s) => ({ palette: !s.palette })), keyOnly: true },
  { id: "run", key: "Ctrl+Enter", run: () => dispatchEvent(new Event("xnz:run")), keyOnly: true },
  { id: "add_files", key: "Ctrl+O", run: () => void pickIntoCurrent().catch(toastError) },
  { id: "paste_files", key: "Ctrl+Shift+V", run: () => void pasteFiles() },
  { id: "home", key: "Ctrl+H", run: () => go({ view: "home" }) },
  { id: "workflows", key: "Ctrl+Shift+F", run: () => go({ view: "workflows" }) },
  { id: "activity", key: "Ctrl+J", run: () => go({ view: "activity" }) },
  { id: "settings", key: "Ctrl+,", run: () => go({ view: "settings" }) },
  { id: "back", key: "Alt+ArrowLeft", run: goBack, keyOnly: true },
  { id: "forward", key: "Alt+ArrowRight", run: goForward, keyOnly: true },
  { id: "sidebar", key: "Ctrl+B", run: () => void updateSettings({ sidebar: !get().settings.sidebar }) },
  {
    id: "pin",
    key: "Ctrl+D",
    run: () => {
      const { route } = get();
      if (route.view === "tool") toggleFavorite(route.id);
    },
    keyOnly: true,
  },
  {
    id: "theme",
    key: "Ctrl+Shift+L",
    run: () => void updateSettings({ theme: document.documentElement.dataset.theme === "dark" ? "light" : "dark" }),
  },
  { id: "language", key: "", run: () => void updateSettings({ lang: getLang() === "en" ? "pt-BR" : "en" }) },
];

/** `null` for a lone modifier. Uses the physical key for letters and digits so Shift doesn't change it. */
export function comboOf(e: KeyboardEvent): string | null {
  if (["Control", "Shift", "Alt", "Meta", "AltGraph", "Dead"].includes(e.key)) return null;
  const phys = /^(?:Key|Digit)(.)$/.exec(e.code)?.[1];
  const key = phys ?? (e.code === "Comma" ? "," : e.code === "Period" ? "." : e.code === "Space" ? "Space" : e.key);
  return [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super", key]
    .filter(Boolean)
    .join("+");
}

const ARROWS: Record<string, string> = { ArrowLeft: "←", ArrowRight: "→", ArrowUp: "↑", ArrowDown: "↓", Super: "Win" };
export const showCombo = (c: string) => c.replace(/Arrow\w+|Super/g, (a) => ARROWS[a] ?? a);
export const rawKey = (id: string) => get().settings.keys[id] ?? COMMANDS.find((c) => c.id === id)?.key ?? "";
export const keyOf = (id: string) => showCombo(rawKey(id)) || undefined;

/** One listener for every in-app shortcut. */
export function listenKeys() {
  const down = (e: KeyboardEvent) => {
    if (e.defaultPrevented) return;
    const combo = comboOf(e);
    if (!combo) return;
    // AltGr arrives as Ctrl+Alt and types characters on ABNT2 and other layouts.
    if (e.getModifierState("AltGraph")) return;
    const cmd = COMMANDS.find((c) => rawKey(c.id) === combo);
    if (!cmd) return;
    // An open dialog owns the keyboard.
    if (document.querySelector("dialog[open]") && cmd.id !== "palette") return;
    e.preventDefault();
    cmd.run();
  };
  addEventListener("keydown", down);
  return () => removeEventListener("keydown", down);
}
