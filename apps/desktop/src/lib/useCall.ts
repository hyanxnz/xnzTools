import { useEffect, useState } from "react";
import { call, toError } from "./ipc";
import type { AppError } from "./types";

/** Result of a quick call that follows what is typed. The previous result stays while the next one is computed. */
export function useCall<R>(
  name: string,
  args: Record<string, unknown> | null,
  delay = 120,
): { data: R | null; error: AppError | null } {
  const [state, setState] = useState<{ data: R | null; error: AppError | null }>({ data: null, error: null });
  const key = args && JSON.stringify(args);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` stands for the values in `args`
  useEffect(() => {
    if (!args) return setState({ data: null, error: null });
    const abort = new AbortController();
    const timer = setTimeout(() => {
      call<R>(name, args, { signal: abort.signal })
        .then((data) => !abort.signal.aborted && setState({ data, error: null }))
        .catch((e) => !abort.signal.aborted && setState({ data: null, error: toError(e) }));
    }, delay);
    return () => {
      clearTimeout(timer);
      abort.abort();
    };
  }, [name, key]);
  return state;
}
