import { ArrowClockwise, FolderOpen, Pause, Play, Record, Stop } from "@phosphor-icons/react";
import { useEffect, useRef, useState } from "react";
import { create } from "zustand";
import { toast, toastError, useToolState } from "@/app/store";
import { clock } from "@/lib/format";
import { t } from "@/lib/i18n";
import { call, fileUrl, ipc } from "@/lib/ipc";
import { Button, IconButton, Select } from "@/ui";
import { reveal } from "@/workbench/FileTable";
import { baseName } from "@/workbench/Pieces";
import type { RecordDevicesResult, RecordLevelResult, RecordStartResult, RecordStopResult } from "./api/system";

const r = (s: string) => t(`audio.record.r.${s}`);
const BARS = 120;

/** Outside the screen, because recording goes on when the user looks at something else. */
const useRec = create<{ state: "idle" | "recording" | "paused"; seconds: number; levels: number[] }>(() => ({
  state: "idle",
  seconds: 0,
  levels: [],
}));
let timer = 0;

export default function Recorder() {
  const [{ device, last }, set] = useToolState("audio.record", { device: "", last: null as RecordStopResult | null });
  const [devices, setDevices] = useState<RecordDevicesResult["devices"] | null>(null);
  const { state, seconds, levels } = useRec();
  const load = () =>
    void call<RecordDevicesResult>("record.devices", {})
      .then((x) => setDevices(x.devices))
      .catch(toastError);
  useEffect(load, []);
  const now =
    devices?.find((d) => d.id === device) ??
    devices?.find((d) => d.default && d.source === "microphone") ??
    devices?.[0];

  const stop = async () => {
    clearInterval(timer);
    useRec.setState({ state: "idle" });
    try {
      const x = await call<RecordStopResult>("record.stop", {});
      set({ last: x });
      if (x.ended) toast(r(`ended_${x.ended}`), { tone: "err" });
    } catch (e) {
      toastError(e);
    }
  };
  const start = async () => {
    const stamp = new Date().toLocaleString("sv").replace(/:/g, "-");
    const path = await ipc.pickSave(`${t("audio.record.s.filename")} ${stamp}.wav`);
    if (!path) return;
    try {
      await call<RecordStartResult>("record.start", { device: now?.id ?? null, path });
    } catch (e) {
      return toastError(e);
    }
    set({ last: null });
    useRec.setState({ state: "recording", seconds: 0, levels: [] });
    timer = window.setInterval(async () => {
      try {
        const l = await call<RecordLevelResult>("record.level", {});
        if (l.state === "ended") return void stop();
        useRec.setState((s) => ({
          seconds: l.seconds,
          levels: l.state === "recording" ? [...s.levels, l.peak].slice(-BARS) : s.levels,
        }));
      } catch {
        clearInterval(timer);
      }
    }, 80);
  };
  const hold = async () => {
    try {
      await call(state === "paused" ? "record.resume" : "record.pause", {});
      useRec.setState({ state: state === "paused" ? "recording" : "paused" });
    } catch (e) {
      toastError(e);
    }
  };
  const toggle = useRef(start);
  toggle.current = state === "idle" ? start : stop;
  useEffect(() => {
    const go = () => void toggle.current();
    addEventListener("xnz:run", go);
    return () => removeEventListener("xnz:run", go);
  }, []);
  const named = (d: RecordDevicesResult["devices"][number]) => `${r(d.source)}: ${d.name}`;
  return (
    <div className="recorder">
      {state === "idle" && (
        <div className="row" style={{ width: "min(460px, 100%)" }}>
          <div className="grow">
            <Select
              label={r("device")}
              value={now?.id ?? ""}
              options={(devices ?? []).map((d) => ({ value: d.id, label: named(d) }))}
              onChange={(v) => set({ device: v })}
            />
          </div>
          <IconButton label={t("ui.refresh")} icon={<ArrowClockwise size={15} />} onClick={load} />
        </div>
      )}
      <div className="wave mat" aria-hidden>
        {Array.from({ length: BARS }, (_, i) => {
          const v = levels[levels.length - BARS + i] ?? 0;
          // Loudness is perceived in decibels: -60 dB is an empty bar.
          const h = v > 0.001 ? 1 + Math.log10(v) / 3 : 0;
          return <i key={i} style={{ height: `${Math.max(1, h * 100)}%` }} />;
        })}
      </div>
      <output className="timer-face mono small">{clock(state === "idle" ? (last?.seconds ?? 0) : seconds)}</output>
      <div className="row">
        {state === "idle" ? (
          <Button
            variant="primary"
            className="run"
            disabled={!now}
            icon={<Record size={16} weight="fill" />}
            onClick={start}
          >
            {t("audio.record.s.start")}
          </Button>
        ) : (
          <>
            <Button variant="primary" className="run" icon={<Stop size={15} weight="fill" />} onClick={stop}>
              {t("audio.record.s.stop")}
            </Button>
            <Button icon={state === "paused" ? <Play size={15} /> : <Pause size={15} />} onClick={hold}>
              {t(state === "paused" ? "audio.record.s.resume" : "audio.record.s.pause")}
            </Button>
          </>
        )}
      </div>
      {devices?.length === 0 && <p className="dim">{t("audio.record.s.none")}</p>}
      {last && state === "idle" && (
        <div className="row recorded">
          <span className="ellipsis grow">{baseName(last.path)}</span>
          {/* biome-ignore lint/a11y/useMediaCaption: the user's own recording */}
          <audio controls src={fileUrl(last.path)} />
          <IconButton
            label={t("ui.show_in_folder")}
            icon={<FolderOpen size={15} />}
            onClick={() => reveal(last.path)}
          />
        </div>
      )}
    </div>
  );
}
