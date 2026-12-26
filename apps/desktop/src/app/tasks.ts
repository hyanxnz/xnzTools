import { create } from "zustand";
import { call } from "@/lib/ipc";
import { toastError } from "./store";

/** Long calls of dedicated screens. They live here so leaving the screen doesn't stop them. */
interface Task {
  progress: unknown;
  stop: () => void;
}
const useTasks = create<Record<string, Task | undefined>>(() => ({}));

export interface TaskHandle<P> {
  running: boolean;
  progress: P | null;
  cancel: () => void;
  /** Resolves to null when cancelled or failed; failures are shown as a toast unless `onError` is given. */
  run: <R>(name: string, args: unknown, onError?: (e: unknown) => void) => Promise<R | null>;
}

export function useTask<P = unknown>(id: string): TaskHandle<P> {
  const task = useTasks((s) => s[id]);
  return {
    running: !!task,
    progress: (task?.progress ?? null) as P | null,
    cancel: () => task?.stop(),
    run: async <R>(name: string, args: unknown, onError: (e: unknown) => void = toastError) => {
      useTasks.getState()[id]?.stop();
      const abort = new AbortController();
      const stop = () => abort.abort();
      let mine: Task = { progress: null, stop };
      // Once a newer run takes the slot, this one stops touching it.
      const put = (next: Task | undefined) => {
        if (useTasks.getState()[id] !== mine) return;
        useTasks.setState({ [id]: next });
        if (next) mine = next;
      };
      useTasks.setState({ [id]: mine });
      try {
        const r = await call<R>(name, args, {
          signal: abort.signal,
          onProgress: (progress) => put({ progress, stop }),
        });
        return abort.signal.aborted ? null : r;
      } catch (e) {
        if (!abort.signal.aborted) onError(e);
        return null;
      } finally {
        put(undefined);
      }
    },
  };
}
