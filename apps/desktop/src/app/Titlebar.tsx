import { ArrowLeft, ArrowRight, MagnifyingGlass, SidebarSimple } from "@phosphor-icons/react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import mark from "@/assets/mark.svg";
import { t } from "@/lib/i18n";
import { IconButton } from "@/ui";
import { jobProgress, useJobs } from "./jobs";
import { go, goBack, goForward, updateSettings, useApp } from "./store";

const win = getCurrentWindow();

function Activity() {
  const running = [...useJobs().values()].filter((j) => !j.summary);
  if (!running.length) return null;
  const value = running.reduce((n, j) => n + jobProgress(j), 0) / running.length;
  return (
    <button
      type="button"
      className="activity"
      onClick={() => go({ view: "activity" })}
      aria-label={t("ui.running_jobs", { n: running.length })}
    >
      <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden>
        <circle cx="8" cy="8" r="6" fill="none" stroke="var(--line-strong)" strokeWidth="2.5" />
        <circle
          cx="8"
          cy="8"
          r="6"
          fill="none"
          stroke="var(--accent)"
          strokeWidth="2.5"
          pathLength="1"
          strokeDasharray={`${value} 1`}
          transform="rotate(-90 8 8)"
        />
      </svg>
      <span className="num">{running.length}</span>
    </button>
  );
}

export function Titlebar() {
  const past = useApp((s) => s.past.length);
  const future = useApp((s) => s.future.length);
  const sidebar = useApp((s) => s.settings.sidebar);
  const [max, setMax] = useState(false);
  useEffect(() => {
    const sync = () => void win.isMaximized().then(setMax);
    sync();
    const off = win.onResized(sync);
    return () => void off.then((f) => f());
  }, []);
  return (
    <header className="titlebar" data-tauri-drag-region>
      <div className="row title-left" data-tauri-drag-region style={{ gap: 2 }}>
        <button type="button" className="brand" onClick={() => go({ view: "home" })} aria-label={t("ui.home")}>
          <img src={mark} alt="" width={20} height={20} draggable={false} />
        </button>
        <IconButton
          small
          label={t("ui.toggle_sidebar")}
          shortcut="Ctrl+B"
          icon={<SidebarSimple size={16} />}
          onClick={() => updateSettings({ sidebar: !sidebar })}
        />
        <IconButton
          small
          label={t("ui.back")}
          shortcut="Alt+←"
          icon={<ArrowLeft size={15} />}
          disabled={!past}
          onClick={goBack}
        />
        <IconButton
          small
          label={t("ui.forward")}
          shortcut="Alt+→"
          icon={<ArrowRight size={15} />}
          disabled={!future}
          onClick={goForward}
        />
      </div>
      <button type="button" className="searchbox" onClick={() => useApp.setState({ palette: true })}>
        <MagnifyingGlass size={14} />
        <span className="grow">{t("ui.search_hint")}</span>
        <kbd>Ctrl K</kbd>
      </button>
      <div className="row title-right" data-tauri-drag-region>
        <Activity />
        <div className="caption">
          <button type="button" aria-label={t("ui.minimize")} onClick={() => win.minimize()}>
            <svg width="10" height="10" aria-hidden>
              <path d="M0 5.5h10" stroke="currentColor" />
            </svg>
          </button>
          <button type="button" aria-label={t(max ? "ui.restore" : "ui.maximize")} onClick={() => win.toggleMaximize()}>
            <svg width="10" height="10" fill="none" stroke="currentColor" aria-hidden>
              {max ? <path d="M.5 2.5h7v7h-7zM2.5 2.5v-2h7v7h-2" /> : <path d="M.5.5h9v9h-9z" />}
            </svg>
          </button>
          <button type="button" className="close" aria-label={t("ui.close")} onClick={() => win.close()}>
            <svg width="10" height="10" stroke="currentColor" aria-hidden>
              <path d="M0 0l10 10M10 0L0 10" />
            </svg>
          </button>
        </div>
      </div>
    </header>
  );
}
