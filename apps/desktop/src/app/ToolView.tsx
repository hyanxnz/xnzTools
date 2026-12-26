import { GlobeSimple, PushPin } from "@phosphor-icons/react";
import { lazy, Suspense, useMemo } from "react";
import { t, toolDesc, toolName } from "@/lib/i18n";
import type { Category } from "@/lib/types";
import { SCREENS } from "@/tools";
import { IconButton } from "@/ui";
import { keyOf } from "./commands";
import { toggleFavorite, useApp } from "./store";
import { ToolList } from "./ToolList";

// The workbenches arrive right after the first screen, so opening the app doesn't wait for them.
const loadFiles = () => import("@/workbench/FileBench");
const loadText = () => import("@/workbench/TextBench");
const FileBench = lazy(() => loadFiles().then((m) => ({ default: m.FileBench })));
const TextBench = lazy(() => loadText().then((m) => ({ default: m.TextBench })));
export const preloadBenches = () => requestIdleCallback(() => void Promise.all([loadFiles(), loadText()]));

export function ToolView({ id }: { id: string }) {
  const spec = useApp((s) => s.tools.get(id));
  const pinned = useApp((s) => s.favorites.includes(id));
  if (!spec) return null;
  const Screen = SCREENS[id];
  return (
    <div className="view tool-view">
      <header className="view-head">
        <h1>{toolName(id)}</h1>
        <p className="dim ellipsis grow">{toolDesc(id)}</p>
        {spec.network && (
          <span className="row faint net-mark" style={{ gap: 5 }}>
            <GlobeSimple size={14} />
            {t("ui.uses_network")}
          </span>
        )}
        <IconButton
          label={t(pinned ? "ui.unpin" : "ui.pin")}
          shortcut={keyOf("pin")}
          aria-pressed={pinned}
          icon={<PushPin size={16} weight={pinned ? "fill" : "regular"} />}
          onClick={() => toggleFavorite(id)}
        />
      </header>
      <div className="view-body">
        <Suspense fallback={<div className="grow" />}>
          {Screen ? (
            <Screen key={id} spec={spec} />
          ) : spec.surface === "text" ? (
            <TextBench key={id} spec={spec} />
          ) : (
            <FileBench key={id} spec={spec} />
          )}
        </Suspense>
      </div>
    </div>
  );
}

export function CategoryView({ id }: { id: Category }) {
  const tools = useApp((s) => s.tools);
  const list = useMemo(() => [...tools.values()].filter((x) => x.category === id), [tools, id]);
  return (
    <div className="view">
      <header className="view-head">
        <h1>{t(`category.${id}`)}</h1>
        <span className="num faint">{list.length}</span>
      </header>
      <div className="view-body scroll category-body">
        <ToolList tools={list} label={t(`category.${id}`)} />
      </div>
    </div>
  );
}
