import { CheckCircle, WarningCircle, X } from "@phosphor-icons/react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { Component, lazy, type ReactNode, Suspense, useEffect, useRef } from "react";
import { t, toolName, useLang } from "@/lib/i18n";
import { onNavigate, onOpenFiles } from "@/lib/ipc";
import { Button, IconButton, TooltipLayer } from "@/ui";
import { ActivityView } from "./ActivityView";
import { openDetected } from "./clipboard";
import { COMMANDS, listenKeys } from "./commands";
import { detectText } from "./detect";
import { Home } from "./Home";
import { Palette } from "./Palette";
import { Sidebar } from "./Sidebar";
import { dismissToast, go, openTool, receive, useApp } from "./store";
import { Titlebar } from "./Titlebar";
import { CategoryView, ToolView } from "./ToolView";

const Settings = lazy(() => import("./Settings"));
const Workflows = lazy(() => import("./Workflows"));
const WorkflowEditor = lazy(() => import("./WorkflowEditor"));

/** A crash in one screen leaves the rest of the app usable. */
class Boundary extends Component<{ children: ReactNode }, { error: Error | null }> {
  override state = { error: null as Error | null };
  static getDerivedStateFromError(error: Error) {
    return { error };
  }
  override render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    return (
      <div className="blank" role="alert">
        <h2>{t("ui.screen_crashed")}</h2>
        <p className="mono selectable dim">{error.message}</p>
        <Button onClick={() => this.setState({ error: null })}>{t("ui.try_again")}</Button>
      </div>
    );
  }
}

function View() {
  const route = useApp((s) => s.route);
  const key = route.view + ("id" in route ? route.id : "");
  return (
    <main className="main" key={key}>
      <Boundary>
        <Suspense fallback={null}>
          {route.view === "home" && <Home />}
          {route.view === "category" && <CategoryView id={route.id} />}
          {route.view === "tool" && <ToolView id={route.id} />}
          {route.view === "activity" && <ActivityView />}
          {route.view === "settings" && <Settings />}
          {route.view === "workflows" && <Workflows />}
          {route.view === "workflow" && <WorkflowEditor id={route.id} />}
        </Suspense>
      </Boundary>
    </main>
  );
}

function PaletteLayer() {
  const open = useApp((s) => s.palette);
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    if (open) ref.current?.showModal();
  }, [open]);
  if (!open) return null;
  const close = () => useApp.setState({ palette: false });
  return (
    <dialog
      ref={ref}
      className="palette-layer"
      aria-label={t("ui.search_hint")}
      onClose={close}
      onPointerDown={(e) => e.target === e.currentTarget && close()}
    >
      <Palette onClose={close} />
    </dialog>
  );
}

function Toasts() {
  const toasts = useApp((s) => s.toasts);
  return (
    <div className="toasts" role="status">
      {toasts.map((x) => (
        <div key={x.id} className="toast">
          {x.tone === "err" ? (
            <WarningCircle size={17} color="var(--err)" />
          ) : (
            <CheckCircle size={17} color="var(--ok)" />
          )}
          <span className="stack grow" style={{ gap: 0 }}>
            <span>{x.text}</span>
            {x.detail && <span className="faint mono ellipsis">{x.detail}</span>}
          </span>
          {x.action && (
            <Button
              small
              onClick={() => {
                x.action?.run();
                dismissToast(x.id);
              }}
            >
              {x.action.label}
            </Button>
          )}
          <IconButton small label={t("ui.close")} icon={<X size={13} />} onClick={() => dismissToast(x.id)} />
        </div>
      ))}
    </div>
  );
}

/** Names the destination while files hover over the window. */
function DropHint() {
  const dragging = useApp((s) => s.dragging);
  const route = useApp((s) => s.route);
  const spec = useApp((s) => (s.route.view === "tool" ? s.tools.get(s.route.id) : undefined));
  if (!dragging) return null;
  const into = spec?.accepts.length ? toolName(spec.id) : route.view === "workflow" ? t("ui.workflow") : null;
  return (
    <div className="drop-hint" aria-hidden>
      <span>{into ? t("ui.drop_into", { name: into }) : t("ui.drop_anywhere")}</span>
    </div>
  );
}

export function App() {
  useLang();
  useEffect(() => {
    const offs = [
      getCurrentWebview().onDragDropEvent(({ payload }) => {
        if (payload.type === "enter") useApp.setState({ dragging: payload.paths.length > 0 });
        else if (payload.type === "leave") useApp.setState({ dragging: false });
        else if (payload.type === "drop") {
          useApp.setState({ dragging: false });
          if (payload.paths.length) void receive(payload.paths);
        }
      }),
      onOpenFiles((paths) => void receive(paths)),
      onNavigate(({ tool, params, view, clip }) => {
        const found = clip === undefined ? undefined : detectText(clip).find((d) => d.tool === tool);
        if (found) return openDetected(found, clip!);
        if (tool) return void openTool(tool, { params });
        if (view?.startsWith("workflow:")) return go({ view: "workflow", id: view.slice(9) });
        if (view?.startsWith("cmd:")) return COMMANDS.find((c) => c.id === view.slice(4))?.run();
        if (view === "home" || view === "settings" || view === "workflows" || view === "activity") go({ view });
      }),
    ];
    const keys = listenKeys();
    return () => {
      keys();
      for (const o of offs) void o.then((f) => f());
    };
  }, []);
  return (
    <div className="app">
      <Titlebar />
      <Sidebar />
      <View />
      <DropHint />
      <PaletteLayer />
      <Toasts />
      <TooltipLayer />
    </div>
  );
}
