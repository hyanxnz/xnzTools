import { useSyncExternalStore } from "react";
import { updateSettings, useApp } from "./store";

const query = matchMedia("(max-width: 900px)");
const watch = (f: () => void) => {
  const change = () => {
    useApp.setState({ peek: false });
    f();
  };
  query.addEventListener("change", change);
  return () => query.removeEventListener("change", change);
};

/** In a narrow window the sidebar folds to icons; opening it there lasts until the window changes. */
export function useSidebarOpen(): boolean {
  const narrow = useSyncExternalStore(watch, () => query.matches);
  return useApp((s) => (narrow ? s.peek : s.settings.sidebar));
}
export function toggleSidebar() {
  const { peek, settings } = useApp.getState();
  if (query.matches) useApp.setState({ peek: !peek });
  else void updateSettings({ sidebar: !settings.sidebar });
}
