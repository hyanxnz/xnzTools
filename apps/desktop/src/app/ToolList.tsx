import { GlobeSimple, PushPin } from "@phosphor-icons/react";
import { t, toolDesc, toolName } from "@/lib/i18n";
import type { ToolSpec } from "@/lib/types";
import { IconButton } from "@/ui";
import { iconOf } from "./icons";
import { openTool, toggleFavorite, useApp } from "./store";

/** Two-line rows in columns, read like an index. */
export function ToolList({ tools, label }: { tools: ToolSpec[]; label: string }) {
  const favorites = useApp((s) => s.favorites);
  return (
    <ul className="tool-list" aria-label={label}>
      {tools.map((x) => {
        const Glyph = iconOf(x.id, x.category);
        const pinned = favorites.includes(x.id);
        return (
          <li key={x.id} className="tool-row">
            <button type="button" className="tool-open" onClick={() => openTool(x.id)}>
              <Glyph size={20} />
              <span className="tool-text">
                <span className="tool-name">
                  {toolName(x.id)}
                  {x.network && <GlobeSimple size={13} aria-label={t("ui.uses_network")} />}
                </span>
                <span className="dim tool-desc">{toolDesc(x.id)}</span>
              </span>
            </button>
            <IconButton
              small
              className="pin"
              label={t(pinned ? "ui.unpin" : "ui.pin")}
              aria-pressed={pinned}
              icon={<PushPin size={14} weight={pinned ? "fill" : "regular"} />}
              onClick={() => toggleFavorite(x.id)}
            />
          </li>
        );
      })}
    </ul>
  );
}
