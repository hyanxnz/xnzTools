import { Pause, Play } from "@phosphor-icons/react";
import { useEffect, useRef, useState } from "react";
import { t } from "@/lib/i18n";
import { fileUrl, frameUrl, waveUrl } from "@/lib/ipc";
import { parseTime, showTime } from "@/lib/time";
import { Button, IconButton } from "@/ui";
import type { StageProps } from "./FileBench";

const k = (s: string) => t(`video.trim.s.${s}`);
const FRAMES = 10;
/** Shortest piece that can be kept. */
const LEAST = 0.05;

/** Plays the file and marks the piece to keep. The marks and the fields in the panel are the same values. */
export function TrimStage({ file, probe, params, onParams }: StageProps) {
  const media = useRef<HTMLVideoElement>(null);
  const strip = useRef<HTMLDivElement>(null);
  const [now, setNow] = useState(0);
  const [playing, setPlaying] = useState(false);
  // Many formats FFmpeg reads can't be played by the webview: those show still frames.
  const [plays, setPlays] = useState(true);
  const sound = file.kind === "audio";
  const length = probe?.duration ?? 0;
  const start = Math.min(parseTime(String(params.start ?? "")) ?? 0, length);
  const end = Math.max(start, Math.min(parseTime(String(params.end ?? "")) ?? length, length));

  // biome-ignore lint/correctness/useExhaustiveDependencies: another file starts over
  useEffect(() => {
    setNow(0);
    setPlaying(false);
    setPlays(true);
  }, [file.path]);

  // `timeupdate` fires four times a second, too coarse for a playhead that must stop at a mark.
  useEffect(() => {
    if (!playing) return;
    let id = 0;
    const tick = () => {
      const m = media.current;
      if (m) {
        if (m.currentTime >= end) {
          m.pause();
          m.currentTime = end;
        }
        setNow(m.currentTime);
      }
      id = requestAnimationFrame(tick);
    };
    id = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(id);
  }, [playing, end]);

  const seek = (to: number) => {
    const v = Math.min(length, Math.max(0, to));
    setNow(v);
    if (media.current && plays) media.current.currentTime = v;
  };
  const toggle = () => {
    const m = media.current;
    if (!m || !plays) return;
    if (!m.paused) return m.pause();
    if (now < start || now >= end - LEAST) seek(start);
    void m.play().catch(() => setPlays(false));
  };
  const mark = (which: "start" | "end", at: number) => {
    const v =
      which === "start" ? Math.min(Math.max(0, at), end - LEAST) : Math.max(Math.min(length, at), start + LEAST);
    // The ends of the file are written as "not set", so the engine knows there is nothing to cut there.
    onParams({ [which]: which === "start" ? (v < 0.01 ? "" : showTime(v)) : v > length - 0.01 ? "" : showTime(v) });
    seek(v);
  };
  const at = (x: number) => {
    const r = strip.current!.getBoundingClientRect();
    return ((x - r.left) / r.width) * length;
  };
  const drag = (run: (time: number) => void) => (e: React.PointerEvent) => {
    if (e.button !== 0 || !length) return;
    e.stopPropagation();
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    const move = (m: Event) => run(at((m as PointerEvent).clientX));
    el.addEventListener("pointermove", move);
    el.addEventListener("lostpointercapture", () => el.removeEventListener("pointermove", move), { once: true });
  };
  const keys = (e: React.KeyboardEvent) => {
    if ((e.target as HTMLElement).tagName === "BUTTON" && (e.key === " " || e.key === "Enter")) return;
    const by = { ArrowLeft: -1, ArrowRight: 1 }[e.key];
    const which = (e.target as HTMLElement).dataset.mark as "start" | "end" | undefined;
    if (by) {
      const step = by * (e.shiftKey ? 1 : 0.1);
      if (which) mark(which, (which === "start" ? start : end) + step);
      else seek(now + step);
    } else if (e.key === " ") toggle();
    else if (e.key.toLowerCase() === "i") mark("start", now);
    else if (e.key.toLowerCase() === "o") mark("end", now);
    else return;
    e.preventDefault();
  };
  const pos = (v: number) => `${length ? (v / length) * 100 : 0}%`;
  const handle = (which: "start" | "end", v: number) => (
    <div
      className="trim-mark"
      data-mark={which}
      role="slider"
      tabIndex={0}
      aria-label={t(`p.${which}`)}
      aria-valuemin={0}
      aria-valuemax={length}
      aria-valuenow={v}
      aria-valuetext={showTime(v)}
      style={{ left: pos(v) }}
      onPointerDown={drag((time) => mark(which, time))}
    />
  );
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: gathers the keys of the player inside
    <div className="trim" onKeyDown={keys}>
      <div className="mat trim-view" data-sound={sound || undefined}>
        {plays ? (
          // biome-ignore lint/a11y/useMediaCaption: the user's own file
          <video
            ref={media}
            key={file.path}
            src={fileUrl(file.path)}
            preload="auto"
            onPlay={() => setPlaying(true)}
            onPause={() => setPlaying(false)}
            onError={() => setPlays(false)}
            onLoadedMetadata={(e) => {
              // A video whose picture can't be decoded still "plays" its sound over nothing.
              if (!sound && !e.currentTarget.videoWidth) setPlays(false);
            }}
            onClick={toggle}
          />
        ) : (
          !sound &&
          length > 0 && <img src={frameUrl(file.path, 960, Math.round(now * 2) / 2)} alt="" draggable={false} />
        )}
      </div>
      <div className="trim-bar">
        <div
          ref={strip}
          className="trim-strip"
          onPointerDown={(e) => {
            seek(at(e.clientX));
            drag(seek)(e);
          }}
        >
          <div className="trim-pictures" aria-hidden>
            {length > 0 &&
              (sound ? (
                <i className="trim-wave" style={{ maskImage: `url("${waveUrl(file.path, 1600)}")` }} />
              ) : (
                Array.from({ length: FRAMES }, (_, i) => (
                  <img key={i} src={frameUrl(file.path, 160, ((i + 0.5) / FRAMES) * length)} alt="" draggable={false} />
                ))
              ))}
          </div>
          <div className="trim-out" style={{ left: 0, width: pos(start) }} />
          <div className="trim-out" style={{ left: pos(end), right: 0 }} />
          <div className="trim-keep" style={{ left: pos(start), width: pos(end - start) }} />
          <div className="trim-now" style={{ left: pos(now) }} />
          {handle("start", start)}
          {handle("end", end)}
        </div>
        <div className="row trim-controls">
          <IconButton
            label={playing ? k("pause") : k("play")}
            icon={playing ? <Pause size={16} weight="fill" /> : <Play size={16} weight="fill" />}
            disabled={!plays || !length}
            onClick={toggle}
          />
          <span className="num">{showTime(now)}</span>
          <span className="grow" />
          <Button small disabled={!length} onClick={() => mark("start", now)}>
            {k("from_here")} <kbd>I</kbd>
          </Button>
          <Button small disabled={!length} onClick={() => mark("end", now)}>
            {k("to_here")} <kbd>O</kbd>
          </Button>
          <span className="num dim">{t("video.trim.s.keeps", { d: showTime(end - start) })}</span>
        </div>
      </div>
    </div>
  );
}
