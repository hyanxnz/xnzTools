import { useEffect, useMemo, useState } from "react";
import { call } from "@/lib/ipc";
import type { Clip } from "./commands";
import { type Detected, detectText } from "./detect";
import { openTool, useApp } from "./store";

export interface ClipOffer {
  paths: string[];
  text: string;
  tools: Detected[];
  image: boolean;
}

/** What is on the clipboard and could be used here. Looked at when the window gains focus; never stored. */
export function useClipboard(): ClipOffer | null {
  const allowed = useApp((s) => s.settings.read_clipboard);
  const known = useApp((s) => s.tools);
  const [clip, setClip] = useState<Clip | null>(null);
  useEffect(() => {
    if (!allowed) return setClip(null);
    const read = () => void call<Clip>("clipboard.read", {}).then(setClip).catch(() => setClip(null));
    read();
    addEventListener("focus", read);
    return () => removeEventListener("focus", read);
  }, [allowed]);
  return useMemo(() => {
    if (!clip) return null;
    const text = clip.text?.trim() ?? "";
    const paths = clip.files.length ? clip.files : clip.image_path && !text ? [clip.image_path] : [];
    const tools = paths.length ? [] : detectText(text).filter((d) => known.has(d.tool));
    return paths.length || tools.length ? { paths, text, tools, image: !clip.files.length && paths.length > 0 } : null;
  }, [clip, known]);
}

export function openDetected(d: Detected, text: string) {
  useApp.setState((s) => ({ tool: { ...s.tool, [d.tool]: { ...(s.tool[d.tool] as object), ...d.state(text) } } }));
  void openTool(d.tool, { params: d.params });
}
