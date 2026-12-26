import { emitTo } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { invoke } from "@tauri-apps/api/core";
import { useEffect, useState } from "react";
import { useLang } from "@/lib/i18n";
import { toastError } from "./store";
import { Palette } from "./Palette";

const win = getCurrentWindow();

/** The small window behind the global shortcut. Choices are carried out by the main window. */
export function Launcher() {
  useLang();
  const [round, setRound] = useState(0);
  useEffect(() => {
    // Each opening starts clean; clicking elsewhere puts it away.
    const off = win.onFocusChanged(({ payload }) => (payload ? setRound((r) => r + 1) : void win.hide()));
    return () => void off.then((f) => f());
  }, []);
  return (
    <div className="launcher">
      <Palette
        key={round}
        onClose={() => void win.hide()}
        onPick={async ({ paths, ...target }) => {
          try {
            await invoke("show_main");
            if (paths) await emitTo("main", "open-files", paths);
            else await emitTo("main", "navigate", target);
          } catch (e) {
            toastError(e);
          }
        }}
      />
    </div>
  );
}
