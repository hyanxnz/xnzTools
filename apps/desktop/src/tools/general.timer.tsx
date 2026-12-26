import { Flag, Pause, Play, Stop } from "@phosphor-icons/react";
import { useEffect, useReducer } from "react";
import { create } from "zustand";
import { toast, useToolState } from "@/app/store";
import { t } from "@/lib/i18n";
import { Button, Segmented } from "@/ui";
import { Num } from "@/workbench/Screen";

const k = (s: string) => t(`general.timer.s.${s}`);

interface Clock {
  /** Moment it was last started, or null while paused. */
  since: number | null;
  /** Milliseconds counted before `since`. */
  before: number;
}
const ZERO: Clock = { since: null, before: 0 };
const elapsed = (c: Clock) => c.before + (c.since === null ? 0 : Date.now() - c.since);

/** Lives outside the screen: a timer must go off wherever the user is. */
const useClocks = create<{ watch: Clock; laps: number[]; timer: Clock; total: number }>(() => ({
  watch: ZERO,
  laps: [],
  timer: ZERO,
  total: 0,
}));
let alarm = 0;

function beep() {
  const ctx = new AudioContext();
  for (const at of [0, 0.25, 0.5, 1, 1.25, 1.5]) {
    const o = ctx.createOscillator();
    const g = ctx.createGain();
    o.frequency.value = 880;
    g.gain.setValueAtTime(0.25, ctx.currentTime + at);
    g.gain.exponentialRampToValueAtTime(0.001, ctx.currentTime + at + 0.18);
    o.connect(g).connect(ctx.destination);
    o.start(ctx.currentTime + at);
    o.stop(ctx.currentTime + at + 0.2);
  }
  setTimeout(() => void ctx.close(), 2500);
}

function setTimer(timer: Clock, total: number) {
  clearTimeout(alarm);
  useClocks.setState({ timer, total });
  if (timer.since === null) return;
  alarm = window.setTimeout(() => {
    useClocks.setState({ timer: ZERO });
    beep();
    toast(k("done"), { action: { label: k("again"), run: () => setTimer({ since: Date.now(), before: 0 }, total) } });
  }, total - elapsed(timer));
}

const show = (ms: number, fine: boolean) => {
  const s = fine ? Math.floor(ms / 1000) : Math.ceil(ms / 1000);
  const two = (n: number) => String(n).padStart(2, "0");
  return `${two(Math.floor(s / 3600))}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}${fine ? `.${two(Math.floor((ms % 1000) / 10))}` : ""}`;
};

export default function TimerScreen() {
  const [{ mode, h, m, s }, set] = useToolState("general.timer", { mode: "timer", h: 0, m: 5, s: 0 });
  const { watch, laps, timer, total } = useClocks();
  const [, tick] = useReducer((n: number) => n + 1, 0);
  const clock = mode === "timer" ? timer : watch;
  const running = clock.since !== null;
  useEffect(() => {
    if (!running) return;
    const i = setInterval(tick, mode === "timer" ? 200 : 33);
    return () => clearInterval(i);
  }, [running, mode]);

  const asked = (h * 3600 + m * 60 + s) * 1000;
  const started = running || clock.before > 0;
  const left = started ? Math.max(0, total - elapsed(timer)) : asked;
  const toggle = () => {
    const next: Clock = running ? { since: null, before: elapsed(clock) } : { since: Date.now(), before: clock.before };
    if (mode === "timer") setTimer(next, started ? total : asked);
    else useClocks.setState({ watch: next });
  };
  const reset = () => (mode === "timer" ? setTimer(ZERO, 0) : useClocks.setState({ watch: ZERO, laps: [] }));
  return (
    <div className="timer">
      <Segmented
        label={k("mode")}
        value={mode}
        onChange={(v) => set({ mode: v })}
        options={["timer", "watch"].map((v) => ({ value: v, label: k(v) }))}
      />
      <output className="timer-face mono" aria-live="off">
        {mode === "timer" ? show(left, false) : show(elapsed(watch), true)}
      </output>
      {mode === "timer" && !started && (
        <div className="row">
          {(["h", "m", "s"] as const).map((u) => (
            <span key={u} className="row" style={{ gap: 5 }}>
              <Num
                label={k(u)}
                width={64}
                min={0}
                max={u === "h" ? 99 : 59}
                value={{ h, m, s }[u]}
                onChange={(v) => set({ [u]: Math.trunc(v) })}
              />
              <span className="dim">{u}</span>
            </span>
          ))}
        </div>
      )}
      <div className="row">
        <Button
          variant="primary"
          className="run"
          disabled={mode === "timer" && !started && asked === 0}
          icon={running ? <Pause size={15} weight="fill" /> : <Play size={15} weight="fill" />}
          onClick={toggle}
        >
          {k(running ? "pause" : started ? "resume" : "start")}
        </Button>
        {mode === "watch" && running && (
          <Button icon={<Flag size={15} />} onClick={() => useClocks.setState({ laps: [elapsed(watch), ...laps] })}>
            {k("lap")}
          </Button>
        )}
        {started && (
          <Button icon={<Stop size={15} />} onClick={reset}>
            {k("reset")}
          </Button>
        )}
      </div>
      {mode === "watch" && laps.length > 0 && (
        <ol className="laps scroll">
          {laps.map((at, i) => (
            <li key={at} className="row num">
              <span className="faint">{laps.length - i}</span>
              <span className="grow">{show(at - (laps[i + 1] ?? 0), true)}</span>
              <span className="dim">{show(at, true)}</span>
            </li>
          ))}
        </ol>
      )}
    </div>
  );
}
