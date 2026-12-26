import { useEffect, useState } from "react";
import { toast, toastError } from "@/app/store";
import { bytes } from "@/lib/format";
import { getLang, t } from "@/lib/i18n";
import { call, ipc } from "@/lib/ipc";
import type { Platform } from "@/tools/api/image";
import type { MediaPlatform } from "@/tools/api/media";

const CALLS: Record<string, string> = { "image.platform": "image.platforms", "video.platform": "media.platforms" };

const limits = (p: Platform | MediaPlatform) =>
  "width" in p
    ? [
        p.flexible ? `${Math.max(p.width, p.height)} px` : `${p.width}×${p.height}`,
        p.formats.join(" / "),
        p.max_bytes && `≤ ${bytes(p.max_bytes)}`,
      ]
    : [
        `≤ ${bytes(p.max_bytes)}`,
        p.max_short_side && `≤ ${p.max_short_side}p`,
        p.max_seconds && `≤ ${p.max_seconds} s`,
        p.max_fps && `≤ ${p.max_fps} fps`,
        p.container.toUpperCase(),
      ];

/** What the chosen service asks for, where that was read and when. Services change these numbers. */
export function PlatformFacts({ tool, platform }: { tool: string; platform: string }) {
  const [all, setAll] = useState<(Platform | MediaPlatform)[]>([]);
  useEffect(() => {
    const name = CALLS[tool];
    if (name) call<(Platform | MediaPlatform)[]>(name, {}).then(setAll).catch(toastError);
  }, [tool]);
  const p = all.find((x) => x.id === platform);
  if (!p) return null;
  const day = new Date(`${p.verified}T12:00`).toLocaleDateString(getLang());
  return (
    <div className="platform-facts">
      <span className="num">{limits(p).filter(Boolean).join("  ")}</span>
      <span className="faint">
        {t("ui.checked_on", { date: day })}{" "}
        <button
          type="button"
          className="link"
          data-tip={t("ui.copy_link")}
          onClick={() => ipc.copyText(p.source).then(() => toast(t("ui.link_copied")))}
        >
          {new URL(p.source).hostname.replace(/^www\./, "")}
        </button>
      </span>
    </div>
  );
}
