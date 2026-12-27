import { DownloadSimple } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { create } from "zustand";
import { toastError } from "@/app/store";
import { bytes } from "@/lib/format";
import { t } from "@/lib/i18n";
import { call } from "@/lib/ipc";
import type { ToolSpec } from "@/lib/types";
import { Button, Callout, Progress } from "@/ui";

interface Component {
  id: string;
  version: string;
  installed: boolean;
  size: number;
  license: string;
  source_url: string;
}
interface InstallProgress {
  phase: string;
  received: number;
  total: number;
}

const useFfmpeg = create<{ ready: boolean | null }>(() => ({ ready: null }));
export const checkFfmpeg = () =>
  call<{ installed: boolean }>("media.status", {})
    .then((s) => useFfmpeg.setState({ ready: s.installed }))
    .catch(() => useFfmpeg.setState({ ready: false }));

/** Turns from true to false when FFmpeg arrives, the moment to look again at what needed it. */
export const useFfmpegMissing = () => useFfmpeg((s) => s.ready === false);

/** `null` while unknown, so the screen doesn't flash an install prompt. */
export function useRequirements(spec: ToolSpec): boolean | null {
  const ready = useFfmpeg((s) => s.ready);
  const needs = spec.requires.includes("ffmpeg");
  useEffect(() => {
    if (needs && ready === null) void checkFfmpeg();
  }, [needs, ready]);
  return needs ? ready : true;
}

export function FfmpegPrompt() {
  const [c, setC] = useState<Component | null>(null);
  const [p, setP] = useState<InstallProgress | null>(null);
  const [abort, setAbort] = useState<AbortController | null>(null);
  useEffect(() => {
    void call<Component[]>("components.list", {}).then((all) => setC(all.find((x) => x.id === "ffmpeg") ?? null));
  }, []);
  const install = async () => {
    const ctl = new AbortController();
    setAbort(ctl);
    setP({ phase: "download", received: 0, total: c?.size ?? 0 });
    try {
      await call<unknown, InstallProgress>(
        "components.install",
        { id: "ffmpeg" },
        { signal: ctl.signal, onProgress: setP },
      );
      await checkFfmpeg();
    } catch (e) {
      toastError(e);
    }
    setAbort(null);
    setP(null);
  };
  if (!c) return null;
  return (
    <Callout
      tone="accent"
      title={t("ui.ffmpeg_title")}
      action={
        p ? (
          <div className="stack" style={{ gap: 6, maxWidth: 420 }}>
            <Progress value={p.total ? p.received / p.total : 0} label={t("ui.ffmpeg_installing")} />
            <div className="row">
              <span className="num grow" style={{ textAlign: "left" }}>
                {p.phase === "download" ? `${bytes(p.received)} / ${bytes(p.total)}` : t("ui.ffmpeg_verifying")}
              </span>
              <Button small onClick={() => abort?.abort()}>
                {t("ui.cancel")}
              </Button>
            </div>
          </div>
        ) : (
          <Button variant="primary" icon={<DownloadSimple size={15} />} onClick={install}>
            {t("ui.ffmpeg_install", { size: bytes(c.size) })}
          </Button>
        )
      }
    >
      {t("ui.ffmpeg_body", { host: new URL(c.source_url).host, license: c.license, version: c.version })}
    </Callout>
  );
}
