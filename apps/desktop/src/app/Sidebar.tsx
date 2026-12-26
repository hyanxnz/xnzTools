import { ClockCounterClockwise, FlowArrow, GearSix, House, type Icon } from "@phosphor-icons/react";
import { useMemo } from "react";
import { t, toolName } from "@/lib/i18n";
import type { Category } from "@/lib/types";
import { CATEGORY_ICON, iconOf } from "./icons";
import { useSidebarOpen } from "./narrow";
import { go, type Route, useApp } from "./store";

export const CATEGORIES: Category[] = [
  "image",
  "video",
  "audio",
  "pdf",
  "files",
  "dev",
  "text",
  "design",
  "network",
  "general",
];

function Item({
  to,
  icon: Glyph,
  label,
  count,
  active,
  compact,
}: {
  to: Route;
  icon: Icon;
  label: string;
  count?: number;
  active: boolean;
  compact: boolean;
}) {
  return (
    <li>
      <button
        type="button"
        className="nav-item"
        aria-current={active ? "page" : undefined}
        data-tip={compact ? label : undefined}
        aria-label={label}
        onClick={() => go(to)}
      >
        <Glyph size={17} weight={active ? "fill" : "regular"} />
        {!compact && <span className="ellipsis grow">{label}</span>}
        {!compact && count !== undefined && <span className="num faint">{count}</span>}
      </button>
    </li>
  );
}

export function Sidebar() {
  const route = useApp((s) => s.route);
  const tools = useApp((s) => s.tools);
  const favorites = useApp((s) => s.favorites);
  const open = useSidebarOpen();
  const compact = !open;
  const counts = useMemo(() => {
    const m = new Map<Category, number>();
    for (const x of tools.values()) m.set(x.category, (m.get(x.category) ?? 0) + 1);
    return m;
  }, [tools]);
  const inTool = route.view === "tool" ? route.id : null;
  const pinnedOpen = inTool !== null && favorites.includes(inTool);
  const category = route.view === "category" ? route.id : inTool && !pinnedOpen ? tools.get(inTool)?.category : null;
  return (
    <nav className="sidebar" data-compact={compact || undefined} aria-label={t("ui.navigation")}>
      <ul>
        <Item
          compact={compact}
          to={{ view: "home" }}
          icon={House}
          label={t("ui.home")}
          active={route.view === "home"}
        />
        <Item
          compact={compact}
          to={{ view: "workflows" }}
          icon={FlowArrow}
          label={t("ui.workflows")}
          active={route.view === "workflows"}
        />
        <Item
          compact={compact}
          to={{ view: "activity" }}
          icon={ClockCounterClockwise}
          label={t("ui.activity")}
          active={route.view === "activity"}
        />
      </ul>
      <div className="nav-scroll scroll">
        <ul aria-label={t("ui.tools")}>
          {CATEGORIES.filter((c) => counts.has(c)).map((c) => (
            <Item
              key={c}
              compact={compact}
              to={{ view: "category", id: c }}
              icon={CATEGORY_ICON[c]}
              label={t(`category.${c}`)}
              count={counts.get(c)}
              active={category === c}
            />
          ))}
        </ul>
        {favorites.length > 0 && (
          <ul aria-label={t("ui.pinned")}>
            {favorites.map((id) => {
              const x = tools.get(id);
              return (
                x && (
                  <Item
                    key={id}
                    compact={compact}
                    to={{ view: "tool", id }}
                    icon={iconOf(id, x.category)}
                    label={toolName(id)}
                    active={inTool === id}
                  />
                )
              );
            })}
          </ul>
        )}
      </div>
      <ul>
        <Item
          compact={compact}
          to={{ view: "settings" }}
          icon={GearSix}
          label={t("ui.settings")}
          active={route.view === "settings"}
        />
      </ul>
    </nav>
  );
}
